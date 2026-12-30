//! SFTP sessions for the Files screen.

use std::path::Path;
use std::sync::Arc;

use ferry_core::connect::proxy_ssm::SshAuth;
use ferry_core::connect::{self, ConnectMethod};
use ferry_core::model::HostSource;
use ferry_core::sftp::{EntryKind, Sftp, SftpError};
use ferry_core::tunnel::Outcome;
use ferry_core::validate;
use ferry_platform::BinaryKind;
use ferry_platform::sftp::SftpChild;

use crate::{FerryCore, FfiError, lock};

#[uniffi::remote(Enum)]
pub enum EntryKind {
    Dir,
    File,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SftpEntry {
    pub name: String,
    pub path: String,
    /// What a link points to; `Other` for sockets, devices and broken links.
    pub kind: EntryKind,
    pub link: bool,
    pub size: u64,
    pub modified_unix: Option<i64>,
}

/// Called on Rust threads at most every 100 ms, and once at the end.
#[uniffi::export(with_foreign)]
pub trait TransferListener: Send + Sync {
    /// Return false to cancel the transfer.
    fn on_progress(&self, done: u64, total: u64) -> bool;
}

/// One ssh connection to one host. Dropping it disconnects.
#[derive(uniffi::Object)]
pub struct SftpSession {
    sftp: Sftp,
    child: SftpChild,
}

fn err(e: SftpError) -> FfiError {
    FfiError::Sftp {
        kind: e.kind,
        detail: e.detail,
    }
}

fn connect_err(o: Outcome) -> FfiError {
    let (kind, detail) = match o {
        Outcome::SsoExpired { profile } => return FfiError::SsoExpired { profile },
        Outcome::Fatal { kind, detail } => (kind, detail),
        Outcome::Retry(detail) => ("Exited".into(), detail),
        Outcome::NormalEnd => ("Exited".into(), String::new()),
    };
    FfiError::Sftp { kind, detail }
}

#[uniffi::export(async_runtime = "tokio")]
impl FerryCore {
    /// Opens an SFTP session: over SSM with the host's SSH settings for EC2, plain ssh otherwise.
    /// ssh cannot prompt here, so password auth and unknown host keys fail (`Password`, `HostKey`).
    pub async fn sftp_open(&self, id: String) -> Result<Arc<SftpSession>, FfiError> {
        validate::host_id(&id)?;
        let (inv, profile) = {
            let inventory = lock(&self.inventory);
            let host = inventory.host(&id)?;
            // An SSM shell carries no SFTP, whatever `connect.ec2` says.
            match inventory.method(host, None, ConnectMethod::SshOverSsm)? {
                ConnectMethod::SshOverSsm => {
                    let (inv, target) = self.ssh_over_ssm(host, None)?;
                    if target.auth == SshAuth::Password {
                        return Err(FfiError::Sftp {
                            kind: "Password".into(),
                            detail: String::new(),
                        });
                    }
                    let profile = match &host.source {
                        HostSource::Ec2 { profile, .. } => Some(profile.clone()),
                        _ => None,
                    };
                    (inv, profile)
                }
                _ => {
                    let ssh = self
                        .binary(BinaryKind::Ssh)
                        .ok_or_else(|| FfiError::MissingBinary { binary: "ssh".into() })?;
                    let inv = connect::invocation(ConnectMethod::Ssh, &ssh, host, &inventory.hosts, None)?;
                    (inv, None)
                }
            }
        };
        let (sftp, child) = ferry_platform::sftp::connect(inv, profile.as_deref())
            .await
            .map_err(connect_err)?;
        Ok(Arc::new(SftpSession { sftp, child }))
    }
}

#[uniffi::export(async_runtime = "tokio")]
impl SftpSession {
    /// Absolute form of `path`; `.` is the home directory.
    pub async fn resolve(&self, path: String) -> Result<String, FfiError> {
        self.sftp.resolve(&path).await.map_err(err)
    }

    /// Directories first, then by name.
    pub async fn list(&self, path: String) -> Result<Vec<SftpEntry>, FfiError> {
        let entries = self.sftp.list(&path).await.map_err(err)?;
        Ok(entries
            .into_iter()
            .map(|e| SftpEntry {
                name: e.name,
                path: e.path,
                kind: e.kind,
                link: e.link,
                size: e.size,
                modified_unix: e.modified_unix,
            })
            .collect())
    }

    /// Downloads to the absolute local path `to`, replacing it only once complete.
    pub async fn download(
        &self,
        from: String,
        to: String,
        listener: Arc<dyn TransferListener>,
    ) -> Result<(), FfiError> {
        let progress = |done, total| listener.on_progress(done, total);
        let to = Path::new(&to);
        self.sftp.download(&from, to, &progress).await.map_err(err)
    }

    /// Uploads a local file into the remote `dir`; `Sftp` error `Exists` unless `replace`.
    pub async fn upload(
        &self,
        from: String,
        dir: String,
        replace: bool,
        listener: Arc<dyn TransferListener>,
    ) -> Result<String, FfiError> {
        let progress = |done, total| listener.on_progress(done, total);
        let from = Path::new(&from);
        self.sftp
            .upload(from, &dir, replace, &progress)
            .await
            .map_err(err)
    }

    /// Ends ssh; requests in flight fail.
    pub fn close(&self) {
        self.child.kill();
    }
}
