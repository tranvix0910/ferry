use crate::{BinaryKind, Platform, ProcessInfo, SafeCommand, SupervisedChild, TerminalKind};
use std::io;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub struct MacOs;

impl Platform for MacOs {
    fn data_dir(&self) -> PathBuf {
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
        home.join("Library/Application Support/Ferry")
    }

    fn find_binary(&self, kind: BinaryKind) -> Option<PathBuf> {
        // GUI apps don't inherit the shell PATH, so check known absolute locations.
        let candidates: &[&str] = match kind {
            BinaryKind::Ssh => &["/usr/bin/ssh"],
            BinaryKind::SessionManagerPlugin => &[
                "/opt/homebrew/bin/session-manager-plugin",
                "/usr/local/bin/session-manager-plugin",
                "/usr/local/sessionmanagerplugin/bin/session-manager-plugin",
            ],
            BinaryKind::AwsCli => &["/opt/homebrew/bin/aws", "/usr/local/bin/aws"],
        };
        candidates
            .iter()
            .map(Path::new)
            .find(|p| p.is_file())
            .map(Path::to_path_buf)
    }

    fn spawn_supervised(&self, cmd: SafeCommand) -> io::Result<SupervisedChild> {
        // Own process group (pgid == pid) so kill_tree reaches grandchildren too.
        let child = cmd.to_command()?.process_group(0).spawn()?;
        Ok(SupervisedChild {
            pid: child.id(),
            child: Mutex::new(child),
        })
    }

    fn kill_tree(&self, child: &SupervisedChild) -> io::Result<()> {
        let pgid = libc::pid_t::try_from(child.pid).map_err(io::Error::other)?;
        let gone = || {
            // Reap the leader, else its zombie keeps the group alive.
            let _ = child.try_wait();
            killpg(pgid, 0).is_err()
        };
        if killpg(pgid, libc::SIGTERM).is_err() {
            let _ = child.try_wait();
            return Ok(()); // already gone
        }
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            if gone() {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = killpg(pgid, libc::SIGKILL);
        let _ = child.child.lock().unwrap_or_else(|e| e.into_inner()).wait();
        Ok(())
    }

    fn port_owner(&self, port: u16) -> Option<ProcessInfo> {
        let out = Command::new("/usr/sbin/lsof")
            .args(["-nP", &format!("-iTCP:{port}"), "-sTCP:LISTEN", "-Fpc"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        parse_lsof(&String::from_utf8_lossy(&out.stdout))
    }

    fn open_terminal(&self, term: TerminalKind, args: &[String]) -> io::Result<()> {
        if term != TerminalKind::TerminalApp {
            return Err(io::ErrorKind::Unsupported.into());
        }
        // First use shows the macOS Automation (TCC) prompt: "Ferry wants to control Terminal".
        let status = Command::new("/usr/bin/osascript")
            .args(terminal_app_argv(args)?)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()?;
        if status.success() {
            Ok(())
        } else {
            Err(io::Error::other(format!("osascript failed: {status}")))
        }
    }

    fn installed_terminals(&self) -> Vec<TerminalKind> {
        [
            (TerminalKind::TerminalApp, "Utilities/Terminal.app"),
            (TerminalKind::ITerm2, "iTerm.app"),
            (TerminalKind::Ghostty, "Ghostty.app"),
            (TerminalKind::WezTerm, "WezTerm.app"),
        ]
        .into_iter()
        .filter(|(_, app)| {
            ["/Applications", "/System/Applications"]
                .iter()
                .any(|dir| Path::new(dir).join(app).is_dir())
        })
        .map(|(kind, _)| kind)
        .collect()
    }
}

fn killpg(pgid: libc::pid_t, sig: libc::c_int) -> io::Result<()> {
    // SAFETY: killpg has no memory-safety preconditions; pgid > 0 is a group we created.
    let rc = unsafe { libc::killpg(pgid, sig) };
    if rc == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// First process in `lsof -F pc` output: lines `p<pid>` then `c<command>`.
fn parse_lsof(out: &str) -> Option<ProcessInfo> {
    let mut lines = out.lines();
    let pid = lines.find_map(|l| l.strip_prefix('p'))?.parse().ok()?;
    let name = lines
        .find_map(|l| l.strip_prefix('c'))
        .unwrap_or_default()
        .to_owned();
    Some(ProcessInfo { pid, name })
}

/// `'…'` for POSIX sh, zsh and fish.
fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// osascript argv. The command is passed as a script argument, not spliced into the
/// script source, so it cannot inject AppleScript; it is shell-quoted for Terminal's shell.
fn terminal_app_argv(args: &[String]) -> io::Result<Vec<String>> {
    let (ferry, _, rest) = crate::connect_argv(args)?;
    let line = std::iter::once(ferry.to_string_lossy().as_ref())
        .chain(rest.iter().map(String::as_str))
        .map(shell_quote)
        .collect::<Vec<_>>()
        .join(" ");
    Ok([
        "-e",
        "on run argv",
        "-e",
        "tell application \"Terminal\"",
        "-e",
        "activate",
        "-e",
        "do script (item 1 of argv)",
        "-e",
        "end tell",
        "-e",
        "end run",
    ]
    .into_iter()
    .map(String::from)
    .chain([line])
    .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group_size(pgid: u32) -> usize {
        let out = Command::new("/usr/bin/pgrep")
            .args(["-g", &pgid.to_string()])
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).lines().count()
    }

    #[test]
    fn kill_tree_kills_child_and_grandchild() {
        let p = MacOs;
        // sh forks a background sleep (grandchild) and waits on a second one.
        let child = p
            .spawn_supervised(SafeCommand::new(
                "/bin/sh",
                ["-c", "/bin/sleep 30 & /bin/sleep 30; wait"],
            ))
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        while group_size(child.pid) < 3 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(group_size(child.pid), 3, "sh + two sleeps");
        p.kill_tree(&child).unwrap();
        assert_eq!(group_size(child.pid), 0);
        assert!(child.try_wait().unwrap().is_some());
    }

    #[test]
    fn port_owner_finds_listener() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let info = MacOs.port_owner(l.local_addr().unwrap().port()).unwrap();
        assert_eq!(info.pid, std::process::id());
        assert!(!info.name.is_empty());
    }

    #[test]
    fn lsof_parsing() {
        assert_eq!(
            parse_lsof("p42\ncssh\nf3\n"),
            Some(ProcessInfo {
                pid: 42,
                name: "ssh".into()
            })
        );
        assert_eq!(parse_lsof(""), None);
    }

    #[test]
    fn terminal_app_script() {
        let args = |id: &str| ["/Apps/Fe rry'/ferry".to_owned(), "connect".into(), id.into()];
        let argv = terminal_app_argv(&args("ssh:it's\"x")).unwrap();
        assert_eq!(
            argv.last().unwrap(),
            r#"'/Apps/Fe rry'\''/ferry' 'connect' 'ssh:it'\''s"x'"#
        );
        assert!(
            argv.iter().rev().skip(1).all(|a| !a.contains("ssh:")),
            "id stays out of the script"
        );
        assert_eq!(argv.iter().filter(|a| *a == "-e").count(), 6);
        for bad in ["ssh:-oProxyCommand=x", "aws:1:us-east-1:i-0123abcd", "x;rm"] {
            assert!(terminal_app_argv(&args(bad)).is_err(), "{bad}");
        }
    }

    #[test]
    fn other_terminals_unsupported() {
        let args = ["/x/ferry".to_owned(), "connect".into(), "ssh:a".into()];
        let e = MacOs.open_terminal(TerminalKind::ITerm2, &args).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::Unsupported);
    }
}
