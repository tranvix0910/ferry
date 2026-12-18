//! Tunnel presets and the supervisor across the FFI (docs/PLAN.md §4.7, §4.9).

use std::collections::HashSet;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use ferry_core::store::{Store, TunnelPid};
use ferry_core::tunnel::{
    self, Config, PortOwner, Sink, Supervisor, TunnelEvent, TunnelMethod, TunnelPreset, TunnelStatus, sso,
};
use ferry_platform::tunnel::PlatformSpawner;

use crate::{CoreEvent, EventListener, FerryCore, FfiError, lock};

#[uniffi::remote(Enum)]
pub enum TunnelMethod {
    Ssm,
    Ssh,
}

#[uniffi::remote(Record)]
pub struct TunnelPreset {
    pub id: String,
    pub name: String,
    pub via_host_id: String,
    pub method: TunnelMethod,
    pub local_port: u16,
    pub remote_host: Option<String>,
    pub remote_port: u16,
    pub auto_reconnect: bool,
    pub start_on_launch: bool,
}

#[uniffi::remote(Enum)]
pub enum TunnelStatus {
    Stopped,
    Starting,
    Up { since_unix: i64 },
    Reconnecting { attempt: u32, next_in_secs: u32 },
    Failed { kind: String, detail: String },
}

#[uniffi::remote(Record)]
pub struct PortOwner {
    pub pid: u32,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TunnelView {
    pub preset: TunnelPreset,
    pub status: TunnelStatus,
}

/// Tunnel children outlive any one async call, so they run on a runtime of their own.
fn runtime() -> &'static tokio::runtime::Runtime {
    static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("ferry-tunnels")
            .enable_all()
            .build()
            .expect("tunnel runtime")
    })
}

pub(crate) struct Tunnels {
    sup: Supervisor<PlatformSpawner>,
    /// A second connection: the supervisor records pids from its own threads.
    store: Arc<Mutex<Store>>,
    listener: Weak<dyn EventListener>,
}

impl Tunnels {
    pub(crate) fn open(listener: &Arc<dyn EventListener>, data_dir: &Path) -> Result<Self, FfiError> {
        let store = Arc::new(Mutex::new(Store::open(data_dir)?));
        let (st, weak) = (store.clone(), Arc::downgrade(listener));
        let sink: Sink = Arc::new(move |e| match e {
            TunnelEvent::Status { preset, status } => {
                // A preset deleted while its tunnel stops must not reappear in the shell.
                if lock(&st).tunnel_preset(&preset.id).ok().flatten().is_none() {
                    return;
                }
                if let Some(l) = weak.upgrade() {
                    l.on_event(CoreEvent::TunnelChanged {
                        view: TunnelView { preset, status },
                    });
                }
            }
            // The status that follows (`Failed { kind: "SsoExpired" }`) tells the shell.
            TunnelEvent::SsoExpired { .. } => {}
            TunnelEvent::Pid { id, pid } => {
                let s = lock(&st);
                let _ = match pid {
                    Some((pid, name)) => s.set_tunnel_pid(&TunnelPid {
                        preset_id: id,
                        pid,
                        name,
                        owner_pid: std::process::id(),
                    }),
                    None => s.clear_tunnel_pid(&id),
                };
            }
        });
        let spawner = PlatformSpawner {
            data_dir: data_dir.to_owned(),
        };
        Ok(Self {
            sup: Supervisor::new(spawner, runtime().handle().clone(), Config::default(), sink),
            store,
            listener: Arc::downgrade(listener),
        })
    }

    /// App launch: kill orphans of a crashed Ferry, restart them and start-on-launch presets,
    /// and watch the SSO cache for tokens about to expire.
    pub(crate) fn launch(&self) {
        let presets = {
            let s = lock(&self.store);
            let orphaned = tunnel::kill_orphans(&s, self.sup.spawner()).unwrap_or_default();
            s.tunnel_presets()
                .unwrap_or_default()
                .into_iter()
                .filter(|p| p.start_on_launch || orphaned.contains(&p.id))
                .collect::<Vec<_>>()
        };
        for p in presets {
            let _ = self.sup.start(p); // a busy port shows up as a Failed status
        }
        let weak = self.listener.clone();
        runtime().spawn(async move {
            let mut reported = HashSet::new();
            let mut tick = tokio::time::interval(Duration::from_secs(60));
            loop {
                tick.tick().await;
                let Some(dir) = sso::cache_dir() else { return };
                let tokens = sso::cached_tokens(&dir);
                let profiles = sso::sso_profiles().await;
                let now = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_or(0, |d| d.as_secs() as i64);
                let Some(l) = weak.upgrade() else { return };
                for (profile, minutes_left) in sso::due(&tokens, &profiles, now, &mut reported) {
                    l.on_event(CoreEvent::SsoExpiring {
                        profile,
                        minutes_left,
                    });
                }
            }
        });
    }

    pub(crate) async fn stop_all(&self) {
        self.sup.stop_all().await;
    }

    fn preset(&self, id: &str) -> Result<TunnelPreset, FfiError> {
        lock(&self.store)
            .tunnel_preset(id)?
            .ok_or_else(|| FfiError::Invalid {
                field: "tunnel".into(),
                value: id.to_owned(),
            })
    }
}

#[uniffi::export(async_runtime = "tokio")]
impl FerryCore {
    /// Saved presets with their live status, sorted by name.
    pub fn tunnels(&self) -> Vec<TunnelView> {
        let presets = lock(&self.tunnels.store).tunnel_presets().unwrap_or_default();
        presets
            .into_iter()
            .map(|preset| TunnelView {
                status: self.tunnels.sup.status(&preset.id),
                preset,
            })
            .collect()
    }

    /// Validates and saves; an empty `id` creates a new preset. Returns the saved preset.
    /// Takes effect on the next start of a running tunnel.
    pub fn save_tunnel(&self, preset: TunnelPreset) -> Result<TunnelPreset, FfiError> {
        let mut p = preset;
        if p.id.is_empty() {
            p.id = tunnel::new_id();
        }
        tunnel::check_preset(&p)?;
        let s = lock(&self.tunnels.store);
        if s.tunnel_presets()?
            .iter()
            .any(|o| o.id != p.id && o.local_port == p.local_port)
        {
            return Err(FfiError::Invalid {
                field: "local port".into(),
                value: p.local_port.to_string(),
            });
        }
        s.save_tunnel_preset(&p)?;
        Ok(p)
    }

    /// Deletes the preset and stops its tunnel (waits up to 3 s for the child).
    pub fn delete_tunnel(&self, id: String) -> Result<(), FfiError> {
        lock(&self.tunnels.store).delete_tunnel_preset(&id)?;
        // Called from shell threads; block on our own runtime from a fresh thread (never inside it).
        std::thread::scope(|s| {
            s.spawn(|| runtime().block_on(self.tunnels.sup.stop(&id)));
        });
        Ok(())
    }

    /// Starts the tunnel. A busy local port fails with `PortInUse` before anything spawns.
    pub async fn start_tunnel(&self, id: String) -> Result<(), FfiError> {
        let p = self.tunnels.preset(&id)?;
        tunnel::check_preset(&p)?;
        self.tunnels.sup.start(p).map_err(|e| FfiError::PortInUse {
            port: e.port,
            by: e.by.name,
            pid: e.by.pid,
        })
    }

    pub async fn stop_tunnel(&self, id: String) {
        self.tunnels.sup.stop(&id).await;
    }

    /// Who holds 127.0.0.1:`port`, if anyone (pid 0 and empty name when the OS does not say).
    pub fn check_port(&self, port: u16) -> Option<PortOwner> {
        tunnel::port_conflict(self.tunnels.sup.spawner(), port)
    }

    /// Wake or network change: probe running tunnels once and retry waiting ones now.
    pub fn on_network_change(&self) {
        self.tunnels.sup.network_changed();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FerryCore;

    struct Quiet;
    impl EventListener for Quiet {
        fn on_event(&self, _: CoreEvent) {}
    }

    fn preset(port: u16) -> TunnelPreset {
        TunnelPreset {
            id: String::new(),
            name: "db".into(),
            via_host_id: "ssh:bastion".into(),
            method: TunnelMethod::Ssh,
            local_port: port,
            remote_host: Some("db.internal".into()),
            remote_port: 5432,
            auto_reconnect: true,
            start_on_launch: false,
        }
    }

    #[test]
    fn save_list_conflict_delete() {
        let dir = tempfile::tempdir().unwrap();
        let core = FerryCore::open(Arc::new(Quiet), dir.path()).unwrap();
        // Hold a port so start fails before anything spawns.
        let busy = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = busy.local_addr().unwrap().port();

        let saved = core.save_tunnel(preset(port)).unwrap();
        assert_eq!(saved.id.len(), 36);
        assert!(
            core.save_tunnel(preset(port)).is_err(),
            "port already used by a preset"
        );
        let mut bad = preset(port + 1);
        bad.remote_host = Some("-oProxyCommand=x".into());
        assert!(core.save_tunnel(bad).is_err());

        let views = core.tunnels();
        assert_eq!(views.len(), 1);
        assert_eq!(views[0].status, TunnelStatus::Stopped);
        assert!(core.check_port(port).is_some());

        let err = runtime()
            .block_on(core.start_tunnel(saved.id.clone()))
            .unwrap_err();
        assert!(
            matches!(err, FfiError::PortInUse { port: p, .. } if p == port),
            "{err:?}"
        );

        core.delete_tunnel(saved.id).unwrap();
        assert!(core.tunnels().is_empty());
    }
}
