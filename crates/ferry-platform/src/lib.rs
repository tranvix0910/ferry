//! OS-specific code behind one trait (docs/PLAN.md §4.2).
//! `unsafe` is allowed here only, and every block must carry a `// SAFETY:` comment.
#![deny(unsafe_op_in_unsafe_fn)]

use std::io;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command, ExitStatus, Stdio};
use std::sync::Mutex;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryKind {
    Ssh,
    SessionManagerPlugin,
    AwsCli,
}

impl BinaryKind {
    /// Settings key whose value, an absolute path, overrides `Platform::find_binary`.
    pub fn setting_key(self) -> &'static str {
        match self {
            BinaryKind::Ssh => "path.ssh",
            BinaryKind::SessionManagerPlugin => "path.session-manager-plugin",
            BinaryKind::AwsCli => "path.aws",
        }
    }
}

/// A user override for a binary: accepted only if absolute and an existing file.
pub fn binary_override(path: &str) -> io::Result<PathBuf> {
    let p = Path::new(path);
    if !p.is_absolute() || path.chars().any(char::is_control) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "path must be absolute",
        ));
    }
    if !p.is_file() {
        return Err(io::Error::new(io::ErrorKind::NotFound, "no such file"));
    }
    Ok(p.to_path_buf())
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
    /// Pipe stdout and stderr (take them with `SupervisedChild::take_output`) instead of closing them.
    pub capture_output: bool,
    /// Pipe stdin (take it with `SupervisedChild::take_stdin`) instead of closing it.
    pub pipe_stdin: bool,
}

impl SafeCommand {
    pub fn new(program: impl Into<PathBuf>, args: impl IntoIterator<Item = impl Into<String>>) -> Self {
        Self {
            program: program.into(),
            args: args.into_iter().map(Into::into).collect(),
            env: Vec::new(),
            capture_output: false,
            pipe_stdin: false,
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
        if self.capture_output {
            cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
        }
        if self.pipe_stdin {
            cmd.stdin(Stdio::piped());
        }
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

    /// The piped stdout and stderr of a `capture_output` command; `None` once taken.
    pub fn take_output(&self) -> (Option<ChildStdout>, Option<ChildStderr>) {
        let mut c = self.child.lock().unwrap_or_else(|e| e.into_inner());
        (c.stdout.take(), c.stderr.take())
    }

    /// The piped stdin of a `pipe_stdin` command; `None` once taken.
    pub fn take_stdin(&self) -> Option<ChildStdin> {
        self.child.lock().unwrap_or_else(|e| e.into_inner()).stdin.take()
    }
}

/// `FERRY_DATA_DIR` (absolute) replaces the per-user data dir, so tests, agents and
/// screenshot runs never touch the user's real ferry.db.
fn data_dir_override() -> Option<PathBuf> {
    std::env::var_os("FERRY_DATA_DIR")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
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
    /// Executable name (no directory) of a live process, e.g. `ssh` or `ssh.exe`.
    fn process_name(&self, pid: u32) -> Option<String>;
    /// Terminates a process that is not our child (and its group on unix): graceful, 3 s, force.
    fn kill_pid(&self, pid: u32);
}

/// Checks `open_terminal` args and returns (ferry path, host id, args after the ferry path).
fn connect_argv(args: &[String]) -> io::Result<(&Path, &str, &[String])> {
    let bad = |m: &str| io::Error::new(io::ErrorKind::InvalidInput, m.to_owned());
    let (ferry, verb, id) = match args {
        [ferry, verb, id] => (ferry, verb, id),
        [ferry, verb, id, flag, m]
            if flag == "--method" && ["ssm", "ssh", "ssh-over-ssm"].contains(&m.as_str()) =>
        {
            (ferry, verb, id)
        }
        _ => {
            return Err(bad(
                "expected [ferry, connect, host id] [--method ssm|ssh|ssh-over-ssm]",
            ));
        }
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

/// Opens an `https://` URL in the default browser: `/usr/bin/open` on macOS, the URL protocol handler on Windows.
pub fn open_url(url: &str) -> io::Result<()> {
    check_url(url)?;
    #[cfg(windows)]
    let status = {
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        Command::new(Path::new(&root).join(r"System32\rundll32.exe"))
            .args(["url.dll,FileProtocolHandler", url])
            .status()?
    };
    #[cfg(not(windows))]
    let status = Command::new("/usr/bin/open").arg(url).status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!("opening the browser failed: {status}")))
    }
}

/// `https://` only, no whitespace or control chars (it reaches argv).
fn check_url(url: &str) -> io::Result<()> {
    let ok = url.starts_with("https://") && !url.chars().any(|c| c.is_control() || c.is_whitespace());
    if ok {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected an https URL",
        ))
    }
}

pub mod sftp;
pub mod tunnel;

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
    fn url_checks() {
        assert!(check_url("https://device.sso.us-east-1.amazonaws.com/?user_code=AB-CD").is_ok());
        for bad in [
            "http://x",
            "file:///etc/passwd",
            "https://x y",
            "https://x\n",
            "-a https://x",
        ] {
            assert!(check_url(bad).is_err(), "{bad:?}");
        }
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
        let ok = s(&[abs, "connect", "ssh:prod", "--method", "ssm"]);
        assert_eq!(connect_argv(&ok).unwrap().2, &ok[1..]);
        assert!(connect_argv(&s(&[abs, "connect", "ssh:prod", "--method", "ssh-over-ssm"])).is_ok());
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
    fn binary_override_checks() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("ssh");
        std::fs::write(&file, "").unwrap();
        let file = file.to_str().unwrap();
        assert_eq!(binary_override(file).unwrap(), Path::new(file));
        assert_eq!(
            binary_override("ssh").unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        let dir_path = dir.path().to_str().unwrap();
        assert_eq!(
            binary_override(dir_path).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        let missing = dir.path().join("nope");
        assert!(binary_override(missing.to_str().unwrap()).is_err());
    }

    #[test]
    fn relative_program_rejected() {
        assert!(SafeCommand::new("sleep", ["1"]).to_command().is_err());
    }
}
