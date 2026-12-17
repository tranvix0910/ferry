//! SSH config hosts (docs/PLAN.md §4.4): aliases from `Host` lines (following `Include`),
//! resolved with the system `ssh -G`, cached by config file mtimes.

use std::collections::HashMap;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::SystemTime;

use crate::model::{Addresses, Host, HostOs, HostSource, HostState, SsmStatus};
use crate::validate;

/// Settings key (`store::Store::setting`): "true" resolves aliases only when used.
/// Unset defaults to on-demand when the config has `Match exec`, which runs a command per `ssh -G`.
pub const RESOLVE_ON_DEMAND_KEY: &str = "ssh.resolve_on_demand";

/// Max concurrent `ssh -G` processes.
pub const RESOLVE_JOBS: usize = 8;

const MAX_INCLUDE_DEPTH: usize = 16;

/// What `ssh -G <alias>` resolved to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolved {
    pub hostname: String,
    pub user: Option<String>,
    pub port: u16,
}

#[derive(Debug, Clone)]
pub struct SshConfig {
    /// The root config passed to `ssh -F`.
    pub config: PathBuf,
    /// Aliases in file order, deduplicated, each passing `validate::ssh_alias`.
    pub aliases: Vec<String>,
    pub has_match_exec: bool,
    /// Every config file read, with its mtime at load time (the cache key).
    files: Vec<(PathBuf, Option<SystemTime>)>,
    resolved: HashMap<String, Resolved>,
}

/// `~/.ssh/config` for `home`.
pub fn user_config(home: &Path) -> PathBuf {
    home.join(".ssh").join("config")
}

fn mtime(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

/// Splits a config line into words, honoring double quotes and `Keyword=value`.
fn words(line: &str) -> Vec<String> {
    let line = line.trim();
    let line = match line.find(|c: char| c == '=' || c.is_whitespace()) {
        Some(i) if line[i..].trim_start().starts_with('=') => {
            let (k, rest) = line.split_at(i);
            format!("{k} {}", rest.trim_start()[1..].trim_start())
        }
        _ => line.to_owned(),
    };
    let (mut out, mut cur, mut quoted, mut any) = (Vec::new(), String::new(), false, false);
    for c in line.chars() {
        match c {
            '"' => (quoted, any) = (!quoted, true),
            c if c.is_whitespace() && !quoted => {
                if any {
                    out.push(std::mem::take(&mut cur));
                }
                any = false;
            }
            c => (cur, any) = (cur + &c.to_string(), true),
        }
    }
    if any {
        out.push(cur);
    }
    out
}

impl SshConfig {
    /// Reads `config` and its includes. Missing or unreadable files yield no aliases, not an error.
    pub fn load(config: &Path, home: &Path) -> Self {
        let mut me = Self {
            config: config.to_owned(),
            aliases: Vec::new(),
            has_match_exec: false,
            files: Vec::new(),
            resolved: HashMap::new(),
        };
        me.read(config, &home.join(".ssh"), home, 0);
        let mut seen = std::collections::HashSet::new();
        me.aliases.retain(|a| seen.insert(a.clone()));
        me
    }

    fn read(&mut self, path: &Path, ssh_dir: &Path, home: &Path, depth: usize) {
        if depth > MAX_INCLUDE_DEPTH || self.files.iter().any(|(p, _)| p == path) {
            return;
        }
        self.files.push((path.to_owned(), mtime(path)));
        let Ok(text) = std::fs::read_to_string(path) else {
            return;
        };
        for line in text.lines() {
            let w = words(line);
            let Some((key, args)) = w.split_first() else {
                continue;
            };
            match key.to_ascii_lowercase().as_str() {
                "host" => self.aliases.extend(
                    args.iter()
                        // Wildcards and negations are patterns, not hosts.
                        .filter(|a| validate::ssh_alias(a).is_ok())
                        .cloned(),
                ),
                "match" => self.has_match_exec |= args.iter().any(|a| a.eq_ignore_ascii_case("exec")),
                "include" => {
                    for arg in args {
                        for file in include_files(arg, ssh_dir, home) {
                            self.read(&file, ssh_dir, home, depth + 1);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// True when any config file changed since `load`.
    // shortcut: a new file matching an existing `Include` glob is not noticed; the file watcher (PLAN §4.4) covers it.
    pub fn is_stale(&self) -> bool {
        self.files.iter().any(|(p, t)| mtime(p) != *t)
    }

    /// Whether to skip eager resolution, given the user's `RESOLVE_ON_DEMAND_KEY` setting.
    pub fn resolve_on_demand(&self, setting: Option<&str>) -> bool {
        setting.map_or(self.has_match_exec, |v| v == "true")
    }

    pub fn resolved(&self, alias: &str) -> Option<&Resolved> {
        self.resolved.get(alias)
    }

    /// Resolves every unresolved alias with up to `RESOLVE_JOBS` parallel `ssh -G` runs.
    pub fn resolve_all(&mut self, ssh: &Path) {
        let todo: Vec<&String> = self
            .aliases
            .iter()
            .filter(|a| !self.resolved.contains_key(*a))
            .collect();
        let next = AtomicUsize::new(0);
        let out = Mutex::new(Vec::new());
        std::thread::scope(|s| {
            for _ in 0..RESOLVE_JOBS.min(todo.len()) {
                s.spawn(|| {
                    while let Some(alias) = todo.get(next.fetch_add(1, Ordering::Relaxed)) {
                        if let Some(r) = resolve(ssh, &self.config, alias) {
                            out.lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .push(((*alias).clone(), r));
                        }
                    }
                });
            }
        });
        self.resolved
            .extend(out.into_inner().unwrap_or_else(|e| e.into_inner()));
    }

    /// Resolves one alias now (the on-demand path) and caches it.
    pub fn resolve_one(&mut self, ssh: &Path, alias: &str) -> Option<&Resolved> {
        if !self.resolved.contains_key(alias) {
            let r = resolve(ssh, &self.config, alias)?;
            self.resolved.insert(alias.to_owned(), r);
        }
        self.resolved.get(alias)
    }

    /// One `Host` per alias; addresses filled from resolved results when present.
    pub fn hosts(&self) -> Vec<Host> {
        let now = SystemTime::now();
        self.aliases
            .iter()
            .map(|alias| {
                let mut addresses = Addresses::default();
                if let Some(r) = self.resolved.get(alias) {
                    match r.hostname.parse::<IpAddr>() {
                        Ok(ip) if is_private(ip) => addresses.private_ip = Some(r.hostname.clone()),
                        Ok(_) => addresses.public_ip = Some(r.hostname.clone()),
                        Err(_) => addresses.public_dns = Some(r.hostname.clone()),
                    }
                }
                Host {
                    id: format!("ssh:{alias}"),
                    name: alias.clone(),
                    source: HostSource::SshConfig { alias: alias.clone() },
                    addresses,
                    tags: Vec::new(),
                    state: HostState::Unknown,
                    ssm: SsmStatus::NotManaged,
                    os: HostOs::Unknown,
                    last_seen: now,
                }
            })
            .collect()
    }
}

fn is_private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_private() || v4.is_loopback() || v4.is_link_local(),
        IpAddr::V6(v6) => v6.is_loopback() || (v6.segments()[0] & 0xfe00) == 0xfc00,
    }
}

/// Expands one `Include` argument: `~/` from `home`, relative paths from `ssh_dir`, then globs.
fn include_files(arg: &str, ssh_dir: &Path, home: &Path) -> Vec<PathBuf> {
    let esc = |p: &Path| glob::Pattern::escape(&p.to_string_lossy());
    let pattern = if let Some(rest) = arg.strip_prefix("~/") {
        format!("{}/{rest}", esc(home))
    } else if Path::new(arg).is_absolute() {
        arg.to_owned()
    } else {
        format!("{}/{arg}", esc(ssh_dir))
    };
    glob::glob(&pattern)
        .map(|g| g.flatten().filter(|p| p.is_file()).collect())
        .unwrap_or_default()
}

/// Runs `<ssh> -F <config> -G -- <alias>` (absolute path, argv only, no shell).
fn resolve(ssh: &Path, config: &Path, alias: &str) -> Option<Resolved> {
    validate::ssh_alias(alias).ok()?;
    if !ssh.is_absolute() {
        return None;
    }
    let mut cmd = Command::new(ssh);
    cmd.arg("-F").arg(config).args(["-G", "--", alias]).env_clear();
    // `Match exec` commands may need these; nothing else is inherited.
    for k in ["HOME", "USER", "LOGNAME", "PATH", "USERPROFILE", "SystemRoot"] {
        if let Some(v) = std::env::var_os(k) {
            cmd.env(k, v);
        }
    }
    let out = cmd.stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    out.status
        .success()
        .then(|| parse_g(&String::from_utf8_lossy(&out.stdout)))?
}

/// Parses `ssh -G` output (`key value` per line, keys lowercase).
fn parse_g(out: &str) -> Option<Resolved> {
    let get = |k: &str| {
        out.lines()
            .find_map(|l| l.strip_prefix(k)?.strip_prefix(' ').map(str::to_owned))
    };
    Some(Resolved {
        hostname: get("hostname")?,
        user: get("user"),
        port: get("port").and_then(|p| p.parse().ok()).unwrap_or(22),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("Home Dir");
        let ssh = home.join(".ssh");
        std::fs::create_dir_all(ssh.join("conf d")).unwrap();
        std::fs::write(
            ssh.join("config"),
            // Includes go first: inside a `Host` block, ssh applies them only when it matches.
            "# top\n\
             Include \"conf d/*.conf\"\n\
             Include ~/.ssh/extra\n\
             Include config\n\
             Host prod-db bastion\n  HostName 10.0.0.5\n  User ec2-user\n  Port 2222\n\
             Host *.internal !secret web-?\n  User x\n\
             host=lower\n  hostname = example.com\n",
        )
        .unwrap();
        std::fs::write(
            ssh.join("conf d/a.conf"),
            "Host alpha\n  HostName 1.2.3.4\nHost prod-db\n",
        )
        .unwrap();
        std::fs::write(ssh.join("conf d/b.conf"), "Host \"beta\" *\n").unwrap();
        std::fs::write(ssh.join("conf d/ignored.txt"), "Host nope\n").unwrap();
        std::fs::write(ssh.join("extra"), "Match host x exec \"true\"\nHost gamma\n").unwrap();
        (dir, home)
    }

    #[test]
    fn words_handle_quotes_and_equals() {
        assert_eq!(
            words("  Include \"a b/*.conf\" c"),
            ["Include", "a b/*.conf", "c"]
        );
        assert_eq!(words("Host=x"), ["Host", "x"]);
        assert_eq!(words("HostName = h"), ["HostName", "h"]);
        assert!(words("   ").is_empty());
    }

    #[test]
    fn collects_aliases_through_includes() {
        let (_d, home) = fixture();
        let c = SshConfig::load(&user_config(&home), &home);
        assert_eq!(
            c.aliases,
            ["alpha", "prod-db", "beta", "gamma", "bastion", "lower"]
        );
        assert!(c.has_match_exec);
        assert!(c.resolve_on_demand(None));
        assert!(!c.resolve_on_demand(Some("false")));
        assert!(!c.is_stale());
    }

    #[test]
    fn stale_after_edit() {
        let (_d, home) = fixture();
        let c = SshConfig::load(&user_config(&home), &home);
        let f = home.join(".ssh/conf d/a.conf");
        let later = SystemTime::now() + std::time::Duration::from_secs(10);
        std::fs::File::options()
            .write(true)
            .open(&f)
            .unwrap()
            .set_modified(later)
            .unwrap();
        assert!(c.is_stale());
    }

    #[test]
    fn missing_config_is_empty() {
        let d = tempfile::tempdir().unwrap();
        let c = SshConfig::load(&d.path().join("nope"), d.path());
        assert!(c.aliases.is_empty());
    }

    #[test]
    fn parses_ssh_g() {
        let r = parse_g("host a\nuser bob\nhostname 10.0.0.5\nport 2222\nhostkeyalias x\n").unwrap();
        assert_eq!(
            r,
            Resolved {
                hostname: "10.0.0.5".into(),
                user: Some("bob".into()),
                port: 2222
            }
        );
        assert!(parse_g("user x\n").is_none());
    }

    #[test]
    fn resolves_with_system_ssh() {
        let ssh = Path::new("/usr/bin/ssh");
        if !ssh.exists() {
            return;
        }
        let (_d, home) = fixture();
        // ssh resolves relative includes against the real user's ~/.ssh, so point at the
        // fixture with an absolute path (with spaces). No `Match exec`: never run config commands.
        let ssh_dir = home.join(".ssh");
        let conf = std::fs::read_to_string(ssh_dir.join("config")).unwrap().replace(
            "Include \"conf d/*.conf\"",
            &format!("Include \"{}/conf d/*.conf\"", ssh_dir.display()),
        );
        std::fs::write(ssh_dir.join("config"), conf).unwrap();
        std::fs::write(ssh_dir.join("extra"), "Host gamma\n").unwrap();
        let mut c = SshConfig::load(&user_config(&home), &home);
        c.resolve_all(ssh);
        assert_eq!(c.resolved("prod-db").unwrap().port, 2222);
        assert_eq!(c.resolved("prod-db").unwrap().user.as_deref(), Some("ec2-user"));
        assert_eq!(c.resolved("alpha").unwrap().hostname, "1.2.3.4");
        assert_eq!(c.resolved("lower").unwrap().hostname, "example.com");
        let hosts = c.hosts();
        assert_eq!(hosts[1].id, "ssh:prod-db");
        assert_eq!(hosts[1].addresses.private_ip.as_deref(), Some("10.0.0.5"));
        assert!(c.resolve_one(ssh, "-oProxyCommand=x").is_none());
    }
}
