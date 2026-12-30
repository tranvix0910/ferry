//! SFTP over the system `ssh` (`ssh -s <host> sftp`): browse, download, upload.
//! `ferry-platform` spawns ssh and hands its stdio to [`Sftp::open`]; nothing here runs a process.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use russh_sftp::client::error::Error as ClientError;
use russh_sftp::client::{Config, SftpSession};
use russh_sftp::protocol::{FileAttributes, OpenFlags, StatusCode};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::task::JoinSet;

use crate::connect::Invocation;

/// `kind`: `Denied`, `NotFound`, `Exists`, `NotAFile`, `Cancelled`, `Closed`, `Local` or `Failed`;
/// connecting adds the kinds of `tunnel::classify`. Shells own the copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SftpError {
    pub kind: String,
    pub detail: String,
}

fn error(kind: &str, detail: impl ToString) -> SftpError {
    SftpError {
        kind: kind.into(),
        detail: detail.to_string(),
    }
}

fn local(e: std::io::Error) -> SftpError {
    error("Local", e)
}

fn remote(e: std::io::Error) -> SftpError {
    ClientError::from(e).into()
}

impl From<ClientError> for SftpError {
    fn from(e: ClientError) -> Self {
        match e {
            ClientError::Status(s) => match s.status_code {
                StatusCode::PermissionDenied => error("Denied", s.error_message),
                StatusCode::NoSuchFile => error("NotFound", s.error_message),
                StatusCode::NoConnection | StatusCode::ConnectionLost => error("Closed", s.error_message),
                _ => error("Failed", s.error_message),
            },
            ClientError::Timeout | ClientError::UnexpectedBehavior(_) => error("Closed", e),
            e => error("Failed", e),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    /// A directory, or a link to one.
    Dir,
    File,
    /// Sockets, devices, broken links.
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub path: String,
    pub kind: EntryKind,
    pub link: bool,
    pub size: u64,
    pub modified_unix: Option<i64>,
}

fn entry_kind(a: &FileAttributes) -> EntryKind {
    let t = a.file_type();
    if t.is_dir() {
        EntryKind::Dir
    } else if t.is_file() {
        EntryKind::File
    } else {
        EntryKind::Other
    }
}

/// Turns the argv of an interactive `ssh` into its SFTP form: no terminal, no prompts, and nothing
/// from `~/.ssh/config` that would open forwards or replace the subsystem.
pub fn invocation(mut ssh: Invocation) -> Invocation {
    let mut args = vec!["-s".to_owned()];
    for o in [
        "BatchMode=yes",
        "RequestTTY=no",
        "RemoteCommand=none",
        "PermitLocalCommand=no",
        "ClearAllForwardings=yes",
        "ForwardX11=no",
        "ForwardAgent=no",
        "ServerAliveInterval=15",
        "ServerAliveCountMax=3",
    ] {
        args.extend(["-o".to_owned(), o.to_owned()]);
    }
    args.append(&mut ssh.args);
    args.push("sftp".into());
    ssh.args = args;
    ssh
}

/// Reports (bytes done, total); returning false cancels the transfer.
pub type Progress<'a> = &'a (dyn Fn(u64, u64) -> bool + Send + Sync);

pub struct Sftp {
    session: Arc<SftpSession>,
}

impl Sftp {
    pub async fn open(
        stream: impl AsyncRead + AsyncWrite + Unpin + Send + 'static,
    ) -> Result<Self, SftpError> {
        let config = Config {
            // SSM adds latency, and the first reply waits for the whole ssh handshake.
            request_timeout_secs: 60,
            max_concurrent_reads: 64,
            max_concurrent_writes: 64,
            ..Config::default()
        };
        let session = SftpSession::new_with_config(stream, config).await?;
        Ok(Self {
            session: Arc::new(session),
        })
    }

    /// Absolute form of `path`; `.` is the home directory.
    pub async fn resolve(&self, path: &str) -> Result<String, SftpError> {
        Ok(self.session.canonicalize(path).await?.to_string())
    }

    /// Directories first, then by name. Links are listed as what they point to.
    pub async fn list(&self, path: &str) -> Result<Vec<Entry>, SftpError> {
        let base = path.trim_end_matches('/');
        let mut out = Vec::new();
        let mut links = JoinSet::new();
        for e in self.session.read_dir(path).await? {
            let name = e.file_name().to_string();
            // The server picks the names; one with a separator could point elsewhere.
            if name.is_empty() || name.contains('/') {
                continue;
            }
            let a = e.metadata();
            let mut entry = Entry {
                path: format!("{base}/{name}"),
                name,
                kind: entry_kind(&a),
                link: a.file_type().is_symlink(),
                size: a.size.unwrap_or(0),
                modified_unix: a.mtime.map(i64::from),
            };
            if entry.link {
                let session = self.session.clone();
                links.spawn(async move {
                    if let Ok(target) = session.metadata(entry.path.clone()).await {
                        entry.kind = entry_kind(&target);
                        entry.size = target.size.unwrap_or(0);
                    }
                    entry
                });
            } else {
                out.push(entry);
            }
        }
        while let Some(e) = links.join_next().await {
            out.extend(e.ok());
        }
        out.sort_by_cached_key(|e| (e.kind != EntryKind::Dir, e.name.to_lowercase(), e.name.clone()));
        Ok(out)
    }

    /// Downloads to `to`, replacing it only once every byte has arrived.
    pub async fn download(&self, from: &str, to: &Path, progress: Progress<'_>) -> Result<(), SftpError> {
        let attrs = self.session.metadata(from).await?;
        if entry_kind(&attrs) != EntryKind::File {
            return Err(error("NotAFile", from)); // reading a pipe or device may never end
        }
        let name = to
            .file_name()
            .filter(|_| to.is_absolute())
            .ok_or_else(|| error("Local", to.display()))?;
        let mut src = self.session.open(from).await?;
        let part = Part(to.with_file_name(format!(".{}.ferry-part", name.to_string_lossy())));
        let mut dst = tokio::fs::File::create(&part.0).await.map_err(local)?;
        copy(
            &mut src,
            &mut dst,
            attrs.size.unwrap_or(0),
            progress,
            remote,
            local,
        )
        .await?;
        dst.sync_all().await.map_err(local)?;
        drop(dst); // Windows cannot rename an open file
        tokio::fs::rename(&part.0, to).await.map_err(local)
    }

    /// Uploads into the directory `dir` under the local file's name and returns the remote path.
    /// An existing file is an `Exists` error unless `replace`; it is then rewritten in place, as
    /// `sftp` and `scp` do, so it keeps its owner, mode and links.
    pub async fn upload(
        &self,
        from: &Path,
        dir: &str,
        replace: bool,
        progress: Progress<'_>,
    ) -> Result<String, SftpError> {
        let name = from
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|_| from.is_absolute())
            .ok_or_else(|| error("Local", from.display()))?;
        let to = format!("{}/{name}", dir.trim_end_matches('/'));
        let mut src = tokio::fs::File::open(from).await.map_err(local)?;
        let meta = src.metadata().await.map_err(local)?;
        if !meta.is_file() {
            return Err(error("NotAFile", from.display()));
        }
        let exists = self.session.try_exists(to.clone()).await?;
        if exists && !replace {
            return Err(error("Exists", to));
        }
        let flags = OpenFlags::WRITE
            | if exists {
                OpenFlags::TRUNCATE
            } else {
                OpenFlags::CREATE | OpenFlags::EXCLUDE
            };
        #[allow(unused_mut)]
        let mut attrs = FileAttributes::empty();
        #[cfg(unix)]
        if !exists {
            use std::os::unix::fs::PermissionsExt;
            attrs.permissions = Some(meta.permissions().mode() & 0o777);
        }
        let mut dst = self
            .session
            .open_with_flags_and_attributes(to.clone(), flags, attrs)
            .await?;
        let copied = copy(&mut src, &mut dst, meta.len(), progress, local, remote).await;
        let closed = dst.close().await.map_err(remote);
        if let Err(e) = copied.and(closed) {
            if !exists {
                let _ = self.session.remove_file(to).await; // no half files under the real name
            }
            return Err(e);
        }
        Ok(to)
    }
}

/// A partial download, removed unless it was renamed into place.
struct Part(PathBuf);

impl Drop for Part {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

async fn copy(
    src: &mut (impl AsyncRead + Unpin),
    dst: &mut (impl AsyncWrite + Unpin),
    total: u64,
    progress: Progress<'_>,
    read_err: fn(std::io::Error) -> SftpError,
    write_err: fn(std::io::Error) -> SftpError,
) -> Result<(), SftpError> {
    let mut buf = vec![0; 64 * 1024];
    let mut done = 0;
    let mut reported: Option<Instant> = None;
    loop {
        if reported.is_none_or(|t| t.elapsed() >= Duration::from_millis(100)) {
            reported = Some(Instant::now());
            if !progress(done, total) {
                return Err(error("Cancelled", ""));
            }
        }
        let n = src.read(&mut buf).await.map_err(read_err)?;
        if n == 0 {
            break;
        }
        dst.write_all(&buf[..n]).await.map_err(write_err)?;
        done += n as u64;
    }
    dst.flush().await.map_err(write_err)?;
    progress(done, total);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ssh_becomes_a_subsystem_call() {
        let inv = invocation(Invocation {
            program: "/usr/bin/ssh".into(),
            args: ["-p", "22", "me@h"].map(String::from).into(),
            env: Vec::new(),
        });
        assert_eq!(inv.args[0], "-s");
        assert_eq!(inv.args[inv.args.len() - 4..], ["-p", "22", "me@h", "sftp"]);
        assert!(inv.args.contains(&"BatchMode=yes".to_owned()));
    }

    /// Against OpenSSH's own server, over pipes: the protocol without ssh.
    #[cfg(unix)]
    #[tokio::test]
    async fn round_trip_with_openssh_sftp_server() {
        let Some(server) = ["/usr/libexec/sftp-server", "/usr/lib/openssh/sftp-server"]
            .into_iter()
            .find(|p| Path::new(p).exists())
        else {
            eprintln!("skipped: no sftp-server");
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let mut child = tokio::process::Command::new(server)
            .current_dir(&root)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let io = tokio::io::join(child.stdout.take().unwrap(), child.stdin.take().unwrap());
        let sftp = Sftp::open(io).await.unwrap();
        let yes: Progress = &|_, _| true;

        let remote = root.join("remote");
        std::fs::create_dir_all(remote.join("Zdir")).unwrap();
        std::os::unix::fs::symlink("Zdir", remote.join("link")).unwrap();
        std::os::unix::fs::symlink("gone", remote.join("broken")).unwrap();
        let rdir = remote.to_str().unwrap();
        assert_eq!(sftp.resolve(".").await.unwrap(), root.to_str().unwrap());

        // Bigger than the read and write windows, and not a multiple of any chunk size.
        let data: Vec<u8> = (0..5_000_003u32).map(|i| ((i * 31) >> 3) as u8).collect();
        let file = root.join("a b.bin");
        std::fs::write(&file, &data).unwrap();
        let path = sftp.upload(&file, rdir, false, yes).await.unwrap();
        assert_eq!(path, format!("{rdir}/a b.bin"));
        assert_eq!(std::fs::read(&path).unwrap(), data);

        let names: Vec<_> = sftp.list(rdir).await.unwrap();
        let names: Vec<_> = names.iter().map(|e| (e.name.as_str(), e.kind, e.link)).collect();
        assert_eq!(
            names,
            [
                ("link", EntryKind::Dir, true),
                ("Zdir", EntryKind::Dir, false),
                ("a b.bin", EntryKind::File, false),
                ("broken", EntryKind::Other, true),
            ]
        );

        // Existing files need `replace`, and shrink to the new content.
        assert_eq!(
            sftp.upload(&file, rdir, false, yes).await.unwrap_err().kind,
            "Exists"
        );
        assert_eq!(std::fs::read(&path).unwrap(), data);
        std::fs::write(&file, "short").unwrap();
        sftp.upload(&file, rdir, true, yes).await.unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"short");

        let big = remote.join("big");
        std::fs::write(&big, &data).unwrap();
        let to = root.join("down");
        sftp.download(big.to_str().unwrap(), &to, yes).await.unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), data);

        // A cancelled download keeps the old file and leaves no partial one.
        std::fs::write(&to, "old").unwrap();
        let no: Progress = &|_, _| false;
        let e = sftp.download(big.to_str().unwrap(), &to, no).await.unwrap_err();
        assert_eq!(e.kind, "Cancelled");
        assert_eq!(std::fs::read(&to).unwrap(), b"old");
        assert!(!root.join(".down.ferry-part").exists());
        // A cancelled new upload is removed.
        std::fs::write(root.join("new"), &data).unwrap();
        assert!(sftp.upload(&root.join("new"), rdir, false, no).await.is_err());
        assert!(!remote.join("new").exists());

        assert_eq!(sftp.list("/nope").await.unwrap_err().kind, "NotFound");
        assert_eq!(sftp.download(rdir, &to, yes).await.unwrap_err().kind, "NotAFile");
        child.kill().await.unwrap();
        assert_eq!(sftp.list(rdir).await.unwrap_err().kind, "Closed");
    }
}
