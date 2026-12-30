//! Spawns the `ssh -s … sftp` behind a [`Sftp`] session.

use std::sync::Arc;
use std::time::Duration;

use ferry_core::connect::Invocation;
use ferry_core::sftp::{Sftp, invocation};
use ferry_core::tunnel::{Outcome, TunnelMethod, classify};
use tokio::process::{ChildStdin, ChildStdout};
use tokio::sync::mpsc;

use crate::{Current, Platform, SafeCommand, SupervisedChild};

/// The ssh process of one session. Dropping it ends ssh; so does Ferry exiting, since ssh then
/// reads EOF.
pub struct SftpChild(Arc<SupervisedChild>);

impl SftpChild {
    /// Ends ssh without waiting for it. Requests in flight fail.
    pub fn kill(&self) {
        let child = self.0.clone();
        std::thread::spawn(move || Current.kill_tree(&child)); // blocks up to 3 s
    }
}

impl Drop for SftpChild {
    fn drop(&mut self) {
        self.kill();
    }
}

/// Runs `ssh` (an interactive ssh argv, see [`invocation`]) as an SFTP session. A failure is
/// classified from ssh's stderr; `profile` labels an expired SSO session.
pub async fn connect(ssh: Invocation, profile: Option<&str>) -> Result<(Sftp, SftpChild), Outcome> {
    let inv = invocation(ssh);
    let retry = |e: std::io::Error| Outcome::Retry(e.to_string());
    let child = Current
        .spawn_supervised(SafeCommand {
            program: inv.program,
            args: inv.args,
            env: inv.env,
            capture_output: true,
            pipe_stdin: true,
        })
        .map_err(retry)?;
    let child = SftpChild(Arc::new(child));
    let (Some(stdin), (Some(stdout), Some(stderr))) = (child.0.take_stdin(), child.0.take_output()) else {
        return Err(Outcome::Retry("ssh has no pipes".into()));
    };
    let (tx, mut rx) = mpsc::unbounded_channel();
    crate::tunnel::pipe_lines(stderr, tx);
    let io = tokio::io::join(
        ChildStdout::from_std(stdout).map_err(retry)?,
        ChildStdin::from_std(stdin).map_err(retry)?,
    );
    match Sftp::open(io).await {
        Ok(sftp) => {
            tokio::spawn(async move { while rx.recv().await.is_some() {} }); // keep stderr drained
            Ok((sftp, child))
        }
        Err(e) => {
            let mut lines = Vec::new();
            while let Ok(Some(l)) = tokio::time::timeout(Duration::from_secs(1), rx.recv()).await {
                lines.push(l);
            }
            if lines.is_empty() {
                lines.push(e.detail);
            }
            Err(classify(TunnelMethod::Ssh, &lines, false, profile))
        }
    }
}
