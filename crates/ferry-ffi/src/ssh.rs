//! SSH over SSM (#32): per-host SSH settings, the in-app terminal's ssh command, and the
//! listening-port probe and forwards that reuse its connection.

use std::path::{Path, PathBuf};

use ferry_core::connect::Invocation;
use ferry_core::connect::proxy_ssm::{self, HostSsh, MuxOp, SshAuth};
use ferry_core::model::{Host, HostSource};
use ferry_core::validate;
use ferry_platform::BinaryKind;

use crate::{FerryCore, FfiError, ferry_cli, io_err, lock};

#[uniffi::remote(Enum)]
pub enum SshAuth {
    Default,
    Key,
    Password,
}

#[uniffi::remote(Enum)]
pub enum MuxOp {
    Check,
    Probe,
    Forward { local: u16, remote: u16 },
    Cancel { local: u16, remote: u16 },
}

/// SSH settings for one EC2 host. `saved` is false until the user saves them (the shell then asks).
#[derive(uniffi::Record)]
pub struct SshSettings {
    pub user: String,
    pub auth: SshAuth,
    pub identity_file: Option<String>,
    pub saved: bool,
}

#[derive(uniffi::Record)]
pub struct DetectedPort {
    pub port: u16,
    pub label: Option<String>,
}

fn not_ec2() -> FfiError {
    FfiError::Invalid {
        field: "method".into(),
        value: "SshOverSsm".into(),
    }
}

impl FerryCore {
    fn ec2_host(&self, id: &str) -> Result<Host, FfiError> {
        validate::host_id(id)?;
        let host = lock(&self.inventory).host(id)?.clone();
        match host.source {
            HostSource::Ec2 { .. } => Ok(host),
            _ => Err(not_ec2()),
        }
    }

    fn ssh(&self) -> Result<PathBuf, FfiError> {
        self.binary(BinaryKind::Ssh)
            .ok_or_else(|| FfiError::MissingBinary { binary: "ssh".into() })
    }

    /// `mux/` in the data dir, created 0700; `None` if that fails (the tab then runs without a master).
    fn mux_dir(&self) -> Option<PathBuf> {
        let dir = self.data_dir.join("mux");
        std::fs::create_dir_all(&dir).ok()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).ok()?;
        }
        Some(dir)
    }

    pub(crate) fn ssh_over_ssm(
        &self,
        host: &Host,
        control: Option<&Path>,
    ) -> Result<(Invocation, HostSsh), FfiError> {
        if !matches!(host.source, HostSource::Ec2 { .. }) {
            return Err(not_ec2());
        }
        let ferry = ferry_cli().ok_or_else(|| FfiError::MissingBinary {
            binary: "ferry".into(),
        })?;
        let target = proxy_ssm::host_ssh(&lock(&self.store), host)?;
        let inv = proxy_ssm::invocation(&self.ssh()?, &ferry, host, &target, control)?;
        Ok((inv, target))
    }

    /// `ssh -o ProxyCommand="<ferry> proxy-ssm ..." <user>@<instance-id>`; no session values involved.
    pub(crate) fn ssh_over_ssm_command(&self, host: &Host) -> Result<String, FfiError> {
        Ok(self.ssh_over_ssm(host, None)?.0.redacted())
    }

    /// The in-app tab's ssh argv; with a `tab` id, a connection master that `mux_argv` reuses.
    pub(crate) fn ssh_over_ssm_argv(&self, host: &Host, tab: Option<&str>) -> Result<Vec<String>, FfiError> {
        let control = tab.and_then(|t| proxy_ssm::control_path(&self.mux_dir()?, t));
        let (inv, _) = self.ssh_over_ssm(host, control.as_deref())?;
        Ok(std::iter::once(inv.program.to_string_lossy().into_owned())
            .chain(inv.args)
            .collect())
    }
}

#[uniffi::export]
impl FerryCore {
    pub fn ssh_settings(&self, id: String) -> Result<SshSettings, FfiError> {
        let host = self.ec2_host(&id)?;
        let s = proxy_ssm::host_ssh(&lock(&self.store), &host)?;
        Ok(SshSettings {
            user: s.user,
            auth: s.auth,
            identity_file: s.identity.map(|p| p.to_string_lossy().into_owned()),
            saved: s.saved,
        })
    }

    /// Saves the host's SSH user and auth. `identity_file` is used only with `SshAuth::Key`.
    pub fn set_ssh_settings(
        &self,
        id: String,
        user: String,
        auth: SshAuth,
        identity_file: Option<String>,
    ) -> Result<(), FfiError> {
        self.ec2_host(&id)?;
        let path = identity_file.map(PathBuf::from);
        Ok(proxy_ssm::save_host_ssh(
            &lock(&self.store),
            &id,
            &user,
            auth,
            path.as_deref(),
        )?)
    }

    /// ssh argv for `op` over the master of the in-app SSH-over-SSM tab `tab` (the id given to
    /// `connect_argv`). It opens no new SSM session and never prompts; without a master it just
    /// exits non-zero.
    pub fn mux_argv(&self, id: String, tab: String, op: MuxOp) -> Result<Vec<String>, FfiError> {
        let host = self.ec2_host(&id)?;
        let target = proxy_ssm::host_ssh(&lock(&self.store), &host)?;
        let dir = self.mux_dir().ok_or_else(|| io_err("ssh control directory"))?;
        let control =
            proxy_ssm::control_path(&dir, &tab).ok_or_else(|| io_err("ssh control path too long"))?;
        let args = proxy_ssm::mux_args(&control, &target.user, &host, op)?;
        Ok(std::iter::once(self.ssh()?.to_string_lossy().into_owned())
            .chain(args)
            .collect())
    }
}

/// Ports from one line of `MuxOp::Probe` output; `None` when the line is not a probe line.
#[uniffi::export]
pub fn parse_ports(line: String) -> Option<Vec<DetectedPort>> {
    Some(
        proxy_ssm::parse_ports(&line)?
            .into_iter()
            .map(|port| DetectedPort {
                port,
                label: proxy_ssm::port_label(port).map(str::to_owned),
            })
            .collect(),
    )
}

/// `preferred`, or the next of the following 20 ports free on 127.0.0.1. Privileged ports map to
/// 8000 above them (80 -> 8080), since binding them needs root.
#[uniffi::export]
pub fn free_local_port(preferred: u16) -> Option<u16> {
    let start = if preferred < 1024 {
        preferred + 8000
    } else {
        preferred
    };
    (start..=start.saturating_add(20)).find(|&p| std::net::TcpListener::bind(("127.0.0.1", p)).is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ports_and_free_port() {
        let ports = parse_ports("ports 0BB8 0016".into()).unwrap();
        assert_eq!(ports.len(), 1);
        assert_eq!(
            (ports[0].port, ports[0].label.as_deref()),
            (3000, Some("grafana"))
        );
        assert!(parse_ports("hello".into()).is_none());
        assert!(free_local_port(80).is_some_and(|p| p >= 8080));
        let held = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let busy = held.local_addr().unwrap().port();
        if busy < u16::MAX - 21 {
            assert_ne!(free_local_port(busy), Some(busy));
        }
    }
}
