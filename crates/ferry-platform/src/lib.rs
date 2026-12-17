//! OS-specific code behind one trait (docs/PLAN.md §4.2).
//! `unsafe` is allowed here only, and every block must carry a `// SAFETY:` comment.
#![deny(unsafe_op_in_unsafe_fn)]

use std::io;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::Mutex;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryKind {
    Ssh,
    SessionManagerPlugin,
    AwsCli,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TerminalKind {
    TerminalApp,
    ITerm2,
    Ghostty,
    WezTerm,
    WindowsTerminal,
    Console,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessInfo {
    pub pid: u32,
    pub name: String,
}

/// Inherited env vars a child may see; everything else is dropped (PLAN §8).
const ENV_ALLOWLIST: &[&str] = &[
    "HOME",
    "USER",
    "LOGNAME",
    "PATH",
    "LANG",
    "LC_ALL",
    "TMPDIR",
    "SSH_AUTH_SOCK",
    "SystemRoot",
    "USERPROFILE",
    "LOCALAPPDATA",
    "APPDATA",
    "TEMP",
    "TMP",
];

/// An argv-only command: absolute program, explicit args, allowlisted env. No shell.
#[derive(Debug, Clone)]
pub struct SafeCommand {
    pub program: PathBuf,
    pub args: Vec<String>,
    /// Extra env set on top of the allowlist. Never put secrets here that could be logged.
    pub env: Vec<(String, String)>,
}

impl SafeCommand {
    pub fn new(program: impl Into<PathBuf>, args: impl IntoIterator<Item = impl Into<String>>) -> Self {
        Self {
            program: program.into(),
            args: args.into_iter().map(Into::into).collect(),
            env: Vec::new(),
        }
    }

    /// Builds the std command with stdio closed. Rejects relative programs (binary planting).
    pub(crate) fn to_command(&self) -> io::Result<Command> {
        if !self.program.is_absolute() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "program path must be absolute",
            ));
        }
        let mut cmd = Command::new(&self.program);
        cmd.args(&self.args)
            .env_clear()
            .envs(
                ENV_ALLOWLIST
                    .iter()
                    .filter_map(|k| Some((*k, std::env::var_os(k)?))),
            )
            .envs(self.env.iter().map(|(k, v)| (k, v)))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        Ok(cmd)
    }
}

/// A background child whose whole process tree `kill_tree` can end.
pub struct SupervisedChild {
    pub pid: u32,
    child: Mutex<Child>,
    #[cfg(windows)]
    job: crate::windows::Job,
}

impl SupervisedChild {
    pub fn try_wait(&self) -> io::Result<Option<ExitStatus>> {
        self.child.lock().unwrap_or_else(|e| e.into_inner()).try_wait()
    }
}

pub trait Platform: Send + Sync {
    fn data_dir(&self) -> PathBuf;
    fn find_binary(&self, kind: BinaryKind) -> Option<PathBuf>;
    fn spawn_supervised(&self, cmd: SafeCommand) -> io::Result<SupervisedChild>;
    fn kill_tree(&self, child: &SupervisedChild) -> io::Result<()>;
    /// Who listens on TCP `port`, if anyone.
    fn port_owner(&self, port: u16) -> Option<ProcessInfo>;
    /// `args` must be `[<absolute ferry path>, "connect", <host id>]`, optionally followed by
    /// `"--method", "ssm" | "ssh"`.
    fn open_terminal(&self, term: TerminalKind, args: &[String]) -> io::Result<()>;
    fn installed_terminals(&self) -> Vec<TerminalKind>;
}

/// Checks `open_terminal` args and returns (ferry path, host id, args after the ferry path).
fn connect_argv(args: &[String]) -> io::Result<(&Path, &str, &[String])> {
    let bad = |m: &str| io::Error::new(io::ErrorKind::InvalidInput, m.to_owned());
    let (ferry, verb, id) = match args {
        [ferry, verb, id] => (ferry, verb, id),
        [ferry, verb, id, flag, m] if flag == "--method" && (m == "ssm" || m == "ssh") => (ferry, verb, id),
        _ => return Err(bad("expected [ferry, connect, host id] [--method ssm|ssh]")),
    };
    let ferry = Path::new(ferry);
    if !ferry.is_absolute() || ferry.to_string_lossy().chars().any(char::is_control) {
        return Err(bad("ferry path must be absolute"));
    }
    if verb != "connect" {
        return Err(bad("only `connect` may run in a terminal"));
    }
    let id = ferry_core::validate::host_id(id).map_err(|e| bad(&e.to_string()))?;
    Ok((ferry, id, &args[1..]))
}

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::MacOs as Current;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::Windows as Current;

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn connect_argv_checks() {
        // "/x" is not absolute on Windows.
        let abs = if cfg!(windows) {
            r"C:\x\ferry.exe"
        } else {
            "/x/ferry"
        };
        let ok = s(&[abs, "connect", "ssh:prod"]);
        assert!(connect_argv(&ok).is_ok());
        let ok = s(&["/x/ferry", "connect", "ssh:prod", "--method", "ssm"]);
        assert_eq!(connect_argv(&ok).unwrap().2, &ok[1..]);
        for bad in [
            s(&["ferry", "connect", "ssh:prod"]),
            s(&["/x/ferry", "tunnel", "ssh:prod"]),
            s(&["/x/ferry", "connect", "ssh:-oProxyCommand=x"]),
            s(&["/x/ferry", "connect"]),
            s(&["/x/ferry", "connect", "ssh:prod", "--method", "telnet"]),
            s(&["/x/ferry", "connect", "ssh:prod", "--print", "ssm"]),
            s(&["/x/ferry", "connect", "ssh:prod", "--method"]),
            s(&["/x/fe\nrry", "connect", "ssh:prod"]),
        ] {
            assert!(connect_argv(&bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn relative_program_rejected() {
        assert!(SafeCommand::new("sleep", ["1"]).to_command().is_err());
    }
}
