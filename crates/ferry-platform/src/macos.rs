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
        if let Some(dir) = crate::data_dir_override() {
            return dir;
        }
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
        let (program, argv) = terminal_argv(term, args)?;
        // First osascript use shows the macOS Automation (TCC) prompt: "Ferry wants to control Terminal".
        let status = Command::new(&program)
            .args(argv)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()?;
        if status.success() {
            Ok(())
        } else {
            Err(io::Error::other(format!(
                "{} failed: {status}",
                program.display()
            )))
        }
    }

    fn process_name(&self, pid: u32) -> Option<String> {
        let out = Command::new("/bin/ps")
            .args(["-o", "comm=", "-p", &pid.to_string()])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        let comm = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        let name = Path::new(&comm).file_name()?.to_string_lossy().into_owned();
        (!name.is_empty()).then_some(name)
    }

    fn kill_pid(&self, pid: u32) {
        let Ok(pid) = libc::pid_t::try_from(pid) else {
            return;
        };
        if pid <= 1 {
            return;
        }
        // Tunnel children lead their own group; anything else gets a plain kill.
        let send = |sig| killpg(pid, sig).or_else(|_| kill(pid, sig));
        if send(libc::SIGTERM).is_err() {
            return;
        }
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            if send(0).is_err() {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = send(libc::SIGKILL);
    }

    fn installed_terminals(&self) -> Vec<TerminalKind> {
        [
            (TerminalKind::TerminalApp, "Utilities/Terminal.app"),
            (TerminalKind::ITerm2, "iTerm.app"),
            (TerminalKind::Ghostty, "Ghostty.app"),
            (TerminalKind::WezTerm, "WezTerm.app"), // started via WEZTERM inside the bundle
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

fn kill(pid: libc::pid_t, sig: libc::c_int) -> io::Result<()> {
    // SAFETY: kill has no memory-safety preconditions; callers pass pid > 1.
    let rc = unsafe { libc::kill(pid, sig) };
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

const WEZTERM: &str = "/Applications/WezTerm.app/Contents/MacOS/wezterm";

/// Program and argv that open `term` running `args`. Every value is passed as argv, never as script source.
fn terminal_argv(term: TerminalKind, args: &[String]) -> io::Result<(PathBuf, Vec<String>)> {
    let (ferry, _, rest) = crate::connect_argv(args)?;
    let ferry = ferry.to_string_lossy().into_owned();
    let direct = |prefix: &[&str]| -> Vec<String> {
        prefix
            .iter()
            .map(|s| s.to_string())
            .chain([ferry.clone()])
            .chain(rest.iter().cloned())
            .collect()
    };
    Ok(match term {
        TerminalKind::TerminalApp => ("/usr/bin/osascript".into(), terminal_app_argv(args)?),
        TerminalKind::ITerm2 => ("/usr/bin/osascript".into(), iterm_argv(args)?),
        // -n opens a new instance even when Ghostty runs; -e takes the rest as the command argv.
        TerminalKind::Ghostty => (
            "/usr/bin/open".into(),
            direct(&["-na", "Ghostty", "--args", "-e"]),
        ),
        TerminalKind::WezTerm => (WEZTERM.into(), direct(&["start", "--"])),
        _ => return Err(io::ErrorKind::Unsupported.into()),
    })
}

/// The connect command as one shell-quoted line for terminals that type it into the user's shell.
fn shell_line(args: &[String]) -> io::Result<String> {
    let (ferry, _, rest) = crate::connect_argv(args)?;
    Ok(std::iter::once(ferry.to_string_lossy().as_ref())
        .chain(rest.iter().map(String::as_str))
        .map(shell_quote)
        .collect::<Vec<_>>()
        .join(" "))
}

/// A fixed AppleScript run with the command line as its only argument.
fn osascript_argv(body: &[&str], line: String) -> Vec<String> {
    ["on run argv"]
        .iter()
        .chain(body)
        .chain(&["end run"])
        .flat_map(|l| ["-e", l])
        .map(String::from)
        .chain([line])
        .collect()
}

fn iterm_argv(args: &[String]) -> io::Result<Vec<String>> {
    Ok(osascript_argv(
        &[
            "tell application \"iTerm\"",
            "activate",
            "set w to (create window with default profile)",
            "tell current session of w to write text (item 1 of argv)",
            "end tell",
        ],
        shell_line(args)?,
    ))
}

/// osascript argv. The command is passed as a script argument, not spliced into the
/// script source, so it cannot inject AppleScript; it is shell-quoted for Terminal's shell.
fn terminal_app_argv(args: &[String]) -> io::Result<Vec<String>> {
    Ok(osascript_argv(
        &[
            "tell application \"Terminal\"",
            "activate",
            "do script (item 1 of argv)",
            "end tell",
        ],
        shell_line(args)?,
    ))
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
    fn process_name_and_kill_pid() {
        let p = MacOs;
        let child = p
            .spawn_supervised(SafeCommand::new("/bin/sleep", ["30"]))
            .unwrap();
        assert_eq!(p.process_name(child.pid).as_deref(), Some("sleep"));
        p.kill_pid(child.pid);
        // Reaped here because it is our child; for a real orphan launchd reaps it.
        let deadline = Instant::now() + Duration::from_secs(3);
        while child.try_wait().unwrap().is_none() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(child.try_wait().unwrap().is_some());
        assert_eq!(p.process_name(child.pid), None);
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
    fn iterm_ghostty_wezterm_argv() {
        let args = [
            "/A b/ferry".to_owned(),
            "connect".into(),
            "ssh:it's".into(),
            "--method".into(),
            "ssh".into(),
        ];
        let (prog, argv) = terminal_argv(TerminalKind::ITerm2, &args).unwrap();
        assert_eq!(prog, Path::new("/usr/bin/osascript"));
        assert_eq!(
            argv.last().unwrap(),
            r"'/A b/ferry' 'connect' 'ssh:it'\''s' '--method' 'ssh'"
        );
        assert!(
            argv.iter().rev().skip(1).all(|a| !a.contains("ssh:")),
            "id stays out of the script"
        );
        assert!(argv.iter().any(|a| a.contains("\"iTerm\"")));

        let (prog, argv) = terminal_argv(TerminalKind::Ghostty, &args).unwrap();
        assert_eq!(prog, Path::new("/usr/bin/open"));
        assert_eq!(
            argv,
            [
                "-na",
                "Ghostty",
                "--args",
                "-e",
                "/A b/ferry",
                "connect",
                "ssh:it's",
                "--method",
                "ssh"
            ]
        );

        let (prog, argv) = terminal_argv(TerminalKind::WezTerm, &args[..3]).unwrap();
        assert_eq!(prog, Path::new(WEZTERM));
        assert_eq!(argv, ["start", "--", "/A b/ferry", "connect", "ssh:it's"]);

        for term in [TerminalKind::ITerm2, TerminalKind::Ghostty, TerminalKind::WezTerm] {
            let bad = [
                "/x/ferry".to_owned(),
                "connect".into(),
                "ssh:-oProxyCommand=x".into(),
            ];
            assert!(terminal_argv(term, &bad).is_err(), "{term:?}");
        }
    }

    #[test]
    fn other_terminals_unsupported() {
        let args = ["/x/ferry".to_owned(), "connect".into(), "ssh:a".into()];
        let e = MacOs
            .open_terminal(TerminalKind::WindowsTerminal, &args)
            .unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::Unsupported);
    }
}
