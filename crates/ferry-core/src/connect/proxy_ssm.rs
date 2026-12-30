//! SSH over SSM (docs/PLAN.md §4.6): `ssh -o ProxyCommand="<ferry> proxy-ssm %h %p --profile <p> --region <r>"
//! <user>@<instance-id>`. `ferry proxy-ssm` starts `AWS-StartSSHSession` and execs the plugin on its stdio.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::{Invocation, SessionDoc, destination, ec2_parts, invalid, profile_name};
use crate::CoreError;
use crate::model::{Addresses, Host, HostOs, HostSource, HostState, SsmStatus};
use crate::store::Store;
use crate::validate;

pub const DOCUMENT: &str = "AWS-StartSSHSession";
pub const DEFAULT_USER: &str = "ec2-user";

/// Settings key for the SSH user of a profile's instances.
pub fn user_setting_key(profile: &str) -> String {
    format!("ssh.user.{profile}")
}

/// `ssh.user.<profile>` from Settings, else `ec2-user`.
pub fn user(store: &Store, profile: &str) -> Result<String, CoreError> {
    Ok(store
        .setting(&user_setting_key(profile))?
        .map(|u| u.trim().to_owned())
        .filter(|u| !u.is_empty())
        .unwrap_or_else(|| DEFAULT_USER.into()))
}

/// How ssh authenticates to one host: ssh's own defaults (agent, `~/.ssh/id_*`), one key file,
/// or a password typed in the terminal. Ferry never stores the password.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SshAuth {
    Default,
    Key,
    Password,
}

/// Per-host SSH settings (`ssh.host.<id>.*`). `saved` is false when they fall back to the profile user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostSsh {
    pub user: String,
    pub auth: SshAuth,
    pub identity: Option<PathBuf>,
    pub saved: bool,
}

fn host_key(id: &str, field: &str) -> String {
    format!("ssh.host.{id}.{field}")
}

/// The host's saved SSH settings, else `ssh.user.<profile>` with ssh's default auth.
pub fn host_ssh(store: &Store, host: &Host) -> Result<HostSsh, CoreError> {
    let (profile, _, _) = ec2_parts(host)?;
    let get = |f| -> Result<Option<String>, CoreError> {
        Ok(store
            .setting(&host_key(&host.id, f))?
            .filter(|v| !v.trim().is_empty()))
    };
    let Some(user) = get("user")? else {
        return Ok(HostSsh {
            user: user(store, profile)?,
            auth: SshAuth::Default,
            identity: None,
            saved: false,
        });
    };
    let auth = match get("auth")?.as_deref() {
        Some("key") => SshAuth::Key,
        Some("password") => SshAuth::Password,
        _ => SshAuth::Default,
    };
    let identity = get("identity")?.map(PathBuf::from);
    Ok(HostSsh {
        user,
        auth: if auth == SshAuth::Key && identity.is_none() {
            SshAuth::Default
        } else {
            auth
        },
        identity: identity.filter(|_| auth == SshAuth::Key),
        saved: true,
    })
}

/// Validates and saves per-host SSH settings. A key file must be an existing absolute path.
pub fn save_host_ssh(
    store: &Store,
    host_id: &str,
    user: &str,
    auth: SshAuth,
    identity: Option<&Path>,
) -> Result<(), CoreError> {
    validate::host_id(host_id)?;
    let user = user.trim();
    destination(Some(user), "i-0")?;
    let identity = match auth {
        SshAuth::Key => {
            let p = identity.ok_or_else(|| invalid("key file", ""))?;
            let s = p
                .to_str()
                .ok_or_else(|| invalid("key file", &p.to_string_lossy()))?;
            if !p.is_absolute() || !p.is_file() || s.contains('"') || s.chars().any(char::is_control) {
                return Err(invalid("key file", s));
            }
            s.to_owned()
        }
        _ => String::new(),
    };
    let auth = match auth {
        SshAuth::Default => "default",
        SshAuth::Key => "key",
        SshAuth::Password => "password",
    };
    store.set_setting(&host_key(host_id, "user"), user)?;
    store.set_setting(&host_key(host_id, "auth"), auth)?;
    store.set_setting(&host_key(host_id, "identity"), &identity)
}

/// ssh options for the auth choice.
fn auth_args(ssh: &HostSsh) -> Vec<String> {
    match (ssh.auth, &ssh.identity) {
        (SshAuth::Key, Some(p)) => vec![
            "-i".into(),
            p.to_string_lossy().into_owned(),
            "-o".into(),
            "IdentitiesOnly=yes".into(),
        ],
        (SshAuth::Password, _) => vec![
            "-o".into(),
            "PubkeyAuthentication=no".into(),
            "-o".into(),
            "PreferredAuthentications=keyboard-interactive,password".into(),
        ],
        _ => Vec::new(),
    }
}

/// The ssh control socket of one terminal tab under `dir`, or `None` when the path would not
/// fit a unix socket (ssh adds a 17-byte suffix while creating it) or ssh cannot parse it.
/// One socket per tab, not per host: closing a tab must not cut another tab's connection.
pub fn control_path(dir: &Path, tab: &str) -> Option<PathBuf> {
    // FNV-1a: any tab id becomes a short, safe file name.
    let hash = tab.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
    });
    let path = dir.join(format!("{hash:016x}"));
    let s = path.to_str()?;
    (cfg!(unix) && s.len() <= 85 && !s.contains('"') && !s.chars().any(char::is_control)).then_some(path)
}

/// `-o ControlPath="<path>"`, with `%` escaped for ssh's token expansion.
fn control_args(path: &Path) -> Vec<String> {
    let s = path.to_string_lossy().replace('%', "%%");
    vec!["-o".into(), format!("ControlPath=\"{s}\"")]
}

/// What to ask the connection master of a terminal session (see [`invocation`] with a control path).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MuxOp {
    /// Exits 0 when the master is up.
    Check,
    /// Prints `ports <hex> <hex> ...` (listening TCP ports) every 3 seconds until closed.
    Probe,
    Forward {
        local: u16,
        remote: u16,
    },
    Cancel {
        local: u16,
        remote: u16,
    },
}

/// Lists listening TCP ports from /proc (Linux) without root. The heartbeat makes it exit by
/// SIGPIPE once the channel closes. No single quotes, so it fits in `sh -c '...'`.
const PROBE: &str = "while :; do echo ports $(grep -h \" 0A \" /proc/net/tcp /proc/net/tcp6 2>/dev/null | cut -d: -f3 | cut -c1-4 | sort -u); sleep 3; done";

/// ssh argv (after the program) for `op` over an existing master. Never authenticates on its own:
/// `ControlMaster=no` plus `BatchMode`, and no ProxyCommand, so a missing master just fails.
pub fn mux_args(control: &Path, user: &str, host: &Host, op: MuxOp) -> Result<Vec<String>, CoreError> {
    let (_, _, instance_id) = ec2_parts(host)?;
    let mut args = control_args(control);
    args.extend(["-o", "ControlMaster=no", "-o", "BatchMode=yes"].map(String::from));
    let fwd = |local: u16, remote: u16| format!("127.0.0.1:{local}:localhost:{remote}");
    match op {
        MuxOp::Check => args.extend(["-O".into(), "check".into()]),
        MuxOp::Forward { local, remote } => {
            args.extend(["-O".into(), "forward".into(), "-L".into(), fwd(local, remote)])
        }
        MuxOp::Cancel { local, remote } => {
            args.extend(["-O".into(), "cancel".into(), "-L".into(), fwd(local, remote)])
        }
        MuxOp::Probe => args.push("-T".into()),
    }
    args.push(destination(Some(user), instance_id)?);
    if op == MuxOp::Probe {
        args.push(format!("sh -c '{PROBE}'"));
    }
    Ok(args)
}

/// Ports from one probe line, minus ssh, DNS, rpcbind and the ephemeral range; `None` for other lines.
pub fn parse_ports(line: &str) -> Option<Vec<u16>> {
    let rest = line.trim().strip_prefix("ports")?;
    let mut ports: Vec<u16> = rest
        .split_whitespace()
        .filter_map(|h| u16::from_str_radix(h, 16).ok())
        .filter(|p| ![0, 22, 53, 111].contains(p) && *p < 32768)
        .collect();
    ports.sort_unstable();
    ports.dedup();
    Some(ports)
}

/// A likely service name for a well-known port, shown next to the port.
pub fn port_label(port: u16) -> Option<&'static str> {
    Some(match port {
        80 | 8000 | 8080 => "http",
        443 | 8443 => "https",
        3000 => "grafana",
        3100 => "loki",
        3306 => "mysql",
        4317 | 4318 => "otlp",
        5432 => "postgres",
        5601 => "kibana",
        6379 => "redis",
        8888 => "jupyter",
        9090 => "prometheus",
        9093 => "alertmanager",
        9200 => "elasticsearch",
        16686 => "jaeger",
        27017 => "mongodb",
        _ => return None,
    })
}

/// `AWS-StartSSHSession` to `port` on the instance.
pub fn session_doc(port: u16) -> SessionDoc {
    SessionDoc {
        name: DOCUMENT,
        parameters: vec![("portNumber".into(), port.to_string())],
    }
}

/// An EC2 host built from `proxy-ssm` arguments, for `start_session_doc` / `ssm_doc_invocation`.
/// The account id is unknown there and unused by both.
pub fn proxy_host(profile: &str, region: &str, instance_id: &str) -> Result<Host, CoreError> {
    let (profile, region, instance_id) = (
        profile_name(profile)?,
        validate::region(region)?,
        validate::instance_id(instance_id)?,
    );
    Ok(Host {
        id: format!("aws:000000000000:{region}:{instance_id}"),
        name: instance_id.into(),
        source: HostSource::Ec2 {
            profile: profile.into(),
            account_id: "000000000000".into(),
            region: region.into(),
            instance_id: instance_id.into(),
            vpc_id: None,
            subnet_id: None,
        },
        addresses: Addresses::default(),
        tags: Vec::new(),
        state: HostState::Unknown,
        ssm: SsmStatus::Online,
        os: HostOs::Unknown,
        last_seen: SystemTime::UNIX_EPOCH,
    })
}

/// `ssh [auth] [-o ControlMaster=auto -o ControlPath=..] -o ProxyCommand=<ferry proxy-ssm ...> <user>@<instance-id>`.
/// `ssh` and `ferry` are absolute paths; `control` makes this ssh the master [`mux_args`] talks to.
pub fn invocation(
    ssh: &Path,
    ferry: &Path,
    host: &Host,
    target: &HostSsh,
    control: Option<&Path>,
) -> Result<Invocation, CoreError> {
    let user = target.user.as_str();
    for p in [ssh, ferry] {
        if !p.is_absolute() {
            return Err(invalid("program", &p.to_string_lossy()));
        }
    }
    validate::host_id(&host.id)?;
    let (profile, region, instance_id) = ec2_parts(host)?;
    let ferry = ferry
        .to_str()
        .ok_or_else(|| invalid("program", &ferry.to_string_lossy()))?;
    let proxy = [
        proxy_quote(ferry)?,
        "proxy-ssm %h %p --profile".into(),
        proxy_quote(profile)?,
        "--region".into(),
        region.into(),
    ]
    .join(" ");
    let mut args = auth_args(target);
    if let Some(c) = control {
        args.extend(["-o".into(), "ControlMaster=auto".into()]);
        args.extend(control_args(c));
    }
    args.extend([
        "-o".into(),
        format!("ProxyCommand={proxy}"),
        destination(Some(user), instance_id)?,
    ]);
    Ok(Invocation {
        program: ssh.to_owned(),
        args,
        env: Vec::new(),
    })
}

/// Quotes one ProxyCommand word. ssh keeps the value verbatim, expands `%` tokens, then hands it to
/// `$SHELL -c` (unix) or `CreateProcess` (Win32-OpenSSH), so: `%` -> `%%`, then sh or Windows quoting.
fn proxy_quote(s: &str) -> Result<String, CoreError> {
    if s.is_empty() || s.chars().any(char::is_control) {
        return Err(invalid("proxy command", s));
    }
    let s = s.replace('%', "%%");
    if cfg!(windows) {
        // shortcut: Windows argv quoting without backslash escaping; paths and profiles never contain `"`.
        if s.contains('"') {
            return Err(invalid("proxy command", &s));
        }
        Ok(format!("\"{s}\""))
    } else {
        Ok(format!("'{}'", s.replace('\'', r"'\''")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(windows))]
    const SSH: &str = "/usr/bin/ssh";
    #[cfg(not(windows))]
    const FERRY: &str = "/Applications/My Apps/Ferry.app/Contents/Helpers/ferry";
    #[cfg(windows)]
    const SSH: &str = r"C:\Windows\System32\OpenSSH\ssh.exe";
    #[cfg(windows)]
    const FERRY: &str = r"C:\Program Files\Ferry\ferry.exe";

    /// What `sh -c` would see after ssh's `%` expansion: single quotes, `\'` outside quotes, `%%` -> `%`.
    fn sh_words(cmd: &str) -> Vec<String> {
        let cmd = cmd.replace("%%", "%");
        let (mut words, mut cur, mut quoted, mut any) = (Vec::new(), String::new(), false, false);
        let mut it = cmd.chars();
        while let Some(c) = it.next() {
            match c {
                '\'' => (quoted, any) = (!quoted, true),
                '\\' if !quoted => cur.push(it.next().unwrap()),
                ' ' if !quoted => {
                    if any || !cur.is_empty() {
                        words.push(std::mem::take(&mut cur));
                    }
                    any = false;
                }
                c => cur.push(c),
            }
        }
        assert!(!quoted, "unbalanced quotes in {cmd}");
        words.push(cur);
        words
    }

    fn target(user: &str) -> HostSsh {
        HostSsh {
            user: user.into(),
            auth: SshAuth::Default,
            identity: None,
            saved: false,
        }
    }

    #[test]
    fn host_settings_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let host = proxy_host("prod", "us-east-1", "i-0123abcd").unwrap();
        store.set_setting(&user_setting_key("prod"), "ubuntu").unwrap();
        assert_eq!(
            host_ssh(&store, &host).unwrap(),
            HostSsh {
                saved: false,
                ..target("ubuntu")
            }
        );
        let key = dir.path().join("id_test");
        std::fs::write(&key, "k").unwrap();
        save_host_ssh(&store, &host.id, " admin ", SshAuth::Key, Some(&key)).unwrap();
        let got = host_ssh(&store, &host).unwrap();
        assert_eq!(
            (got.user.as_str(), got.auth, got.saved),
            ("admin", SshAuth::Key, true)
        );
        assert_eq!(got.identity.as_deref(), Some(key.as_path()));
        assert_eq!(
            auth_args(&got)[..2],
            ["-i".to_owned(), key.to_string_lossy().into_owned()]
        );
        save_host_ssh(&store, &host.id, "admin", SshAuth::Password, Some(&key)).unwrap();
        let got = host_ssh(&store, &host).unwrap();
        assert_eq!((got.auth, got.identity.as_deref()), (SshAuth::Password, None));
        assert!(auth_args(&got).contains(&"PubkeyAuthentication=no".to_owned()));
        // Bad users and missing or relative key files are refused.
        assert!(save_host_ssh(&store, &host.id, "-oProxyCommand=x", SshAuth::Default, None).is_err());
        assert!(save_host_ssh(&store, &host.id, "a", SshAuth::Key, None).is_err());
        assert!(save_host_ssh(&store, &host.id, "a", SshAuth::Key, Some(Path::new("id_rsa"))).is_err());
        assert!(
            save_host_ssh(
                &store,
                &host.id,
                "a",
                SshAuth::Key,
                Some(&dir.path().join("nope"))
            )
            .is_err()
        );
    }

    #[cfg(unix)]
    #[test]
    fn mux_and_ports() {
        let host = proxy_host("prod", "us-east-1", "i-0123abcd").unwrap();
        let dir = Path::new("/Users/a b/Library/Application Support/Ferry/mux");
        let cp = control_path(dir, "tab-1").unwrap();
        assert_eq!(cp, control_path(dir, "tab-1").unwrap());
        assert_ne!(cp, control_path(dir, "tab-2").unwrap());
        assert_eq!(control_path(dir, "../x").unwrap().parent(), Some(dir));
        assert!(control_path(&Path::new("/x").join("y".repeat(90)), "tab-1").is_none());
        let inv = invocation(SSH.as_ref(), FERRY.as_ref(), &host, &target("ubuntu"), Some(&cp)).unwrap();
        assert_eq!(inv.args[..3], ["-o", "ControlMaster=auto", "-o"]);
        assert_eq!(inv.args[3], format!("ControlPath=\"{}\"", cp.display()));
        let fwd = mux_args(
            &cp,
            "ubuntu",
            &host,
            MuxOp::Forward {
                local: 3001,
                remote: 3000,
            },
        )
        .unwrap();
        assert_eq!(
            fwd[fwd.len() - 5..],
            [
                "-O",
                "forward",
                "-L",
                "127.0.0.1:3001:localhost:3000",
                "ubuntu@i-0123abcd"
            ]
            .map(String::from)
        );
        assert!(fwd.contains(&"ControlMaster=no".to_owned()) && fwd.contains(&"BatchMode=yes".to_owned()));
        let probe = mux_args(&cp, "ubuntu", &host, MuxOp::Probe).unwrap();
        assert_eq!(probe[probe.len() - 2], "ubuntu@i-0123abcd");
        assert!(probe.last().unwrap().starts_with("sh -c 'while"));
        assert_eq!(probe.last().unwrap().matches('\'').count(), 2);
        assert_eq!(
            parse_ports("ports 0016 0BB8 1F90 0BB8 0035 E1A2 2382"),
            Some(vec![3000, 8080, 9090])
        );
        assert_eq!(parse_ports("ports"), Some(vec![]));
        assert_eq!(parse_ports("Last login: today"), None);
        assert_eq!(port_label(3000), Some("grafana"));
    }

    #[test]
    fn ssh_over_ssm_argv() {
        let host = proxy_host("dev's%prod", "ap-southeast-1", "i-0123abcd").unwrap();
        let inv = invocation(SSH.as_ref(), FERRY.as_ref(), &host, &target("ubuntu"), None).unwrap();
        assert_eq!(inv.program, Path::new(SSH));
        assert!(inv.env.is_empty());
        assert_eq!(inv.args.len(), 3);
        assert_eq!(inv.args[0], "-o");
        assert_eq!(inv.args[2], "ubuntu@i-0123abcd");
        let proxy = inv.args[1].strip_prefix("ProxyCommand=").unwrap();
        if cfg!(windows) {
            assert_eq!(
                proxy,
                format!("\"{FERRY}\" proxy-ssm %h %p --profile \"dev's%%prod\" --region ap-southeast-1")
            );
        } else {
            assert_eq!(
                proxy,
                format!("'{FERRY}' proxy-ssm %h %p --profile 'dev'\\''s%%prod' --region ap-southeast-1")
            );
            assert_eq!(
                sh_words(proxy),
                [
                    FERRY,
                    "proxy-ssm",
                    "%h",
                    "%p",
                    "--profile",
                    "dev's%prod",
                    "--region",
                    "ap-southeast-1"
                ]
            );
        }
    }

    #[test]
    fn rejects_bad_values() {
        let host = proxy_host("prod", "us-east-1", "i-0123abcd").unwrap();
        assert!(invocation("ssh".as_ref(), FERRY.as_ref(), &host, &target("ec2-user"), None).is_err());
        assert!(invocation(SSH.as_ref(), "ferry".as_ref(), &host, &target("ec2-user"), None).is_err());
        for user in ["-oProxyCommand=x", "a b", "a@b", ""] {
            assert!(
                invocation(SSH.as_ref(), FERRY.as_ref(), &host, &target(user), None).is_err(),
                "{user:?}"
            );
        }
        assert!(proxy_host("-x", "us-east-1", "i-0123abcd").is_err());
        assert!(proxy_host("p", "us-east-1;", "i-0123abcd").is_err());
        assert!(proxy_host("p", "us-east-1", "i-xyz").is_err());
    }

    #[test]
    fn session_doc_and_user_setting() {
        assert_eq!(
            session_doc(22).parameters,
            [("portNumber".to_owned(), "22".to_owned())]
        );
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        assert_eq!(user(&store, "prod").unwrap(), "ec2-user");
        store.set_setting(&user_setting_key("prod"), "ubuntu").unwrap();
        assert_eq!(user(&store, "prod").unwrap(), "ubuntu");
    }
}
