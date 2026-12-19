//! SSH over SSM (docs/PLAN.md §4.6): `ssh -o ProxyCommand="<ferry> proxy-ssm %h %p --profile <p> --region <r>"
//! <user>@<instance-id>`. `ferry proxy-ssm` starts `AWS-StartSSHSession` and execs the plugin on its stdio.

use std::path::Path;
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

/// `ssh -o ProxyCommand=<ferry proxy-ssm ...> <user>@<instance-id>`. `ssh` and `ferry` are absolute paths.
pub fn invocation(ssh: &Path, ferry: &Path, host: &Host, user: &str) -> Result<Invocation, CoreError> {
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
    Ok(Invocation {
        program: ssh.to_owned(),
        args: vec![
            "-o".into(),
            format!("ProxyCommand={proxy}"),
            destination(Some(user), instance_id)?,
        ],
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

    #[test]
    fn ssh_over_ssm_argv() {
        let host = proxy_host("dev's%prod", "ap-southeast-1", "i-0123abcd").unwrap();
        let inv = invocation(SSH.as_ref(), FERRY.as_ref(), &host, "ubuntu").unwrap();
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
        assert!(invocation("ssh".as_ref(), FERRY.as_ref(), &host, "ec2-user").is_err());
        assert!(invocation(SSH.as_ref(), "ferry".as_ref(), &host, "ec2-user").is_err());
        for user in ["-oProxyCommand=x", "a b", "a@b", ""] {
            assert!(
                invocation(SSH.as_ref(), FERRY.as_ref(), &host, user).is_err(),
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
