//! The real tunnel [`Spawner`]: `ssh -N -L …` or `session-manager-plugin` port forwarding (PLAN §4.7).

use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};

use ferry_core::connect::{self, ConnectMethod};
use ferry_core::model::HostSource;
use ferry_core::store::Store;
use ferry_core::tunnel::{Outcome, PortOwner, Spawned, Spawner, TunnelChild, TunnelMethod, TunnelPreset};
use tokio::sync::mpsc;

use crate::{BinaryKind, Current, Platform, SafeCommand, SupervisedChild};

/// Spawns tunnels for hosts cached in the store at `data_dir`.
pub struct PlatformSpawner {
    pub data_dir: PathBuf,
}

pub struct PlatformChild {
    child: SupervisedChild,
    name: String,
}

impl TunnelChild for PlatformChild {
    fn pid(&self) -> u32 {
        self.child.pid
    }
    fn name(&self) -> String {
        self.name.clone()
    }
    fn exited(&self) -> Option<bool> {
        match self.child.try_wait() {
            Ok(Some(s)) => Some(s.success()),
            Ok(None) => None,
            Err(_) => Some(false),
        }
    }
    fn kill(&self) {
        let _ = Current.kill_tree(&self.child);
    }
}

fn fatal(kind: &str, detail: impl Into<String>) -> Outcome {
    Outcome::Fatal {
        kind: kind.into(),
        detail: detail.into(),
    }
}

/// `path.<tool>` from settings if valid, else the detected binary.
fn binary(store: &Store, kind: BinaryKind) -> Option<PathBuf> {
    store
        .setting(kind.setting_key())
        .ok()
        .flatten()
        .and_then(|p| crate::binary_override(p.trim()).ok())
        .or_else(|| Current.find_binary(kind))
}

pub(crate) fn pipe_lines(r: impl Read + Send + 'static, tx: mpsc::UnboundedSender<String>) {
    std::thread::spawn(move || {
        for line in BufReader::new(r).lines() {
            let Ok(line) = line else { break };
            if tx.send(line).is_err() {
                break;
            }
        }
    });
}

impl Spawner for PlatformSpawner {
    type Child = PlatformChild;

    async fn spawn(&self, p: &TunnelPreset) -> Result<Spawned<PlatformChild>, Outcome> {
        // shortcut: opens the store per spawn (spawns are rare); share the app's connection if it shows up in profiles.
        let store = Store::open(&self.data_dir)?;
        let hosts = store.load_hosts()?;
        let host = hosts
            .iter()
            .find(|h| h.id == p.via_host_id)
            .ok_or_else(|| fatal("UnknownHost", p.via_host_id.clone()))?;
        let (kind, bin_name) = match p.method {
            TunnelMethod::Ssm => (BinaryKind::SessionManagerPlugin, "session-manager-plugin"),
            TunnelMethod::Ssh => (BinaryKind::Ssh, "ssh"),
        };
        let program = binary(&store, kind).ok_or_else(|| fatal("MissingBinary", bin_name))?;
        drop(store);
        let (inv, profile) = match p.method {
            TunnelMethod::Ssh => {
                let mut inv = connect::invocation(ConnectMethod::Ssh, &program, host, &hosts, None)?;
                let mut args = ferry_core::tunnel::ssh_forward_args(p)?;
                args.append(&mut inv.args);
                inv.args = args;
                (inv, None)
            }
            TunnelMethod::Ssm => {
                let doc = ferry_core::tunnel::ssm_document(p)?;
                let session = connect::start_session_doc(host, Some(&doc)).await?;
                let profile = match &host.source {
                    HostSource::Ec2 { profile, .. } => Some(profile.clone()),
                    _ => None,
                };
                (
                    connect::ssm_doc_invocation(&program, host, &session, &doc)?,
                    profile,
                )
            }
        };
        let name = Path::new(&inv.program)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let cmd = SafeCommand {
            program: inv.program,
            args: inv.args,
            env: inv.env,
            capture_output: true,
            pipe_stdin: false,
        };
        let child = Current
            .spawn_supervised(cmd)
            .map_err(|e| Outcome::Retry(e.to_string()))?;
        // The plugin reports on stdout, ssh on stderr; classify both.
        let (tx, rx) = mpsc::unbounded_channel();
        let (out, err) = child.take_output();
        if let Some(o) = out {
            pipe_lines(o, tx.clone());
        }
        if let Some(e) = err {
            pipe_lines(e, tx);
        }
        Ok(Spawned {
            child: PlatformChild { child, name },
            stderr: rx,
            profile,
        })
    }

    fn port_owner(&self, port: u16) -> Option<PortOwner> {
        Current.port_owner(port).map(|o| PortOwner {
            pid: o.pid,
            name: o.name,
        })
    }

    fn process_name(&self, pid: u32) -> Option<String> {
        Current.process_name(pid)
    }

    fn kill_pid(&self, pid: u32) {
        Current.kill_pid(pid);
    }
}
