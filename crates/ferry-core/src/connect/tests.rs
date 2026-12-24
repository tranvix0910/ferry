use std::path::PathBuf;
use std::time::SystemTime;

use super::*;
use crate::model::{Addresses, HostOs, HostState};

// Program paths must be absolute on the OS running the tests.
#[cfg(not(windows))]
const PLUGIN: &str = "/opt/homebrew/bin/session-manager-plugin";
#[cfg(not(windows))]
const SSH: &str = "/usr/bin/ssh";
#[cfg(windows)]
const PLUGIN: &str = r"C:\Program Files\Amazon\SessionManagerPlugin\bin\session-manager-plugin.exe";
#[cfg(windows)]
const SSH: &str = r"C:\Windows\System32\OpenSSH\ssh.exe";

fn host(id: &str, source: HostSource, ssm: SsmStatus) -> Host {
    Host {
        id: id.into(),
        name: "web".into(),
        source,
        addresses: Addresses::default(),
        tags: vec![],
        state: HostState::Running,
        ssm,
        os: HostOs::Linux,
        last_seen: SystemTime::UNIX_EPOCH,
    }
}

fn ec2(instance_id: &str, region: &str, profile: &str, ssm: SsmStatus) -> Host {
    host(
        "aws:123456789012:us-east-1:i-0123abcd",
        HostSource::Ec2 {
            profile: profile.into(),
            account_id: "123456789012".into(),
            region: region.into(),
            instance_id: instance_id.into(),
            vpc_id: None,
            subnet_id: None,
        },
        ssm,
    )
}

fn ssh_host(alias: &str) -> Host {
    host(
        &format!("ssh:{alias}"),
        HostSource::SshConfig { alias: alias.into() },
        SsmStatus::NotManaged,
    )
}

fn manual(hostname: &str, user: Option<&str>, port: u16) -> Host {
    host(
        "manual:3f2504e0-4f89-11d3-9a0c-0305e82c3301",
        HostSource::Manual {
            hostname: hostname.into(),
            user: user.map(Into::into),
            port,
            identity: None,
        },
        SsmStatus::NotManaged,
    )
}

fn fake_session() -> Session {
    Session {
        session_id: "alice-0a1b2c3d".into(),
        stream_url: "wss://ssmmessages.us-east-1.amazonaws.com/v1/data-channel/alice-0a1b2c3d".into(),
        token_value: "SECRET-TOKEN-VALUE".into(),
    }
}

fn ssm_inv(h: &Host) -> Result<Invocation, CoreError> {
    invocation(
        ConnectMethod::SsmShell,
        PLUGIN.as_ref(),
        h,
        &[],
        Some(&fake_session()),
    )
}

fn ssh_inv(h: &Host, hosts: &[Host]) -> Result<Invocation, CoreError> {
    invocation(ConnectMethod::Ssh, SSH.as_ref(), h, hosts, None)
}

#[test]
fn ssm_shell_argv() {
    let inv = ssm_inv(&ec2("i-0123abcd", "us-east-1", "prod", SsmStatus::Online)).unwrap();
    assert_eq!(inv.program, PathBuf::from(PLUGIN));
    assert_eq!(
        inv.args,
        [
            "AWS_SSM_START_SESSION_RESPONSE",
            "us-east-1",
            "StartSession",
            "prod",
            r#"{"Target":"i-0123abcd"}"#,
            "https://ssm.us-east-1.amazonaws.com",
        ]
    );
    let (k, v) = &inv.env[0];
    assert_eq!(k, SSM_RESPONSE_ENV);
    let v: serde_json::Value = serde_json::from_str(v).unwrap();
    assert_eq!(v["SessionId"], "alice-0a1b2c3d");
    assert_eq!(v["TokenValue"], "SECRET-TOKEN-VALUE");
    assert!(v["StreamUrl"].as_str().unwrap().starts_with("wss://"));
}

#[test]
fn token_never_in_args_or_display() {
    let inv = ssm_inv(&ec2("i-0123abcd", "us-east-1", "prod", SsmStatus::Online)).unwrap();
    assert!(inv.args.iter().all(|a| !a.contains("SECRET")));
    assert!(!inv.redacted().contains("SECRET"));
    assert!(!format!("{inv:?}").contains("SECRET"));
    assert!(!format!("{:?}", fake_session()).contains("SECRET"));
}

#[test]
fn china_endpoint() {
    let inv = ssm_inv(&ec2("i-0123abcd", "cn-north-1", "cn", SsmStatus::Online)).unwrap();
    assert_eq!(inv.args[5], "https://ssm.cn-north-1.amazonaws.com.cn");
}

#[test]
fn ssh_alias_argv() {
    let inv = ssh_inv(&ssh_host("prod-db"), &[]).unwrap();
    assert_eq!(inv.program, PathBuf::from(SSH));
    assert_eq!(inv.args, ["prod-db"]);
    assert!(inv.env.is_empty());
}

#[test]
fn ssh_manual_argv() {
    let inv = ssh_inv(&manual("10.0.0.5", Some("ec2-user"), 2222), &[]).unwrap();
    assert_eq!(inv.args, ["-p", "2222", "ec2-user@10.0.0.5"]);
    let mut m = manual("box.example.com", None, 22);
    let key = if cfg!(windows) {
        r"C:\Users\a\.ssh\id_ed25519"
    } else {
        "/Users/a/.ssh/id_ed25519"
    };
    if let HostSource::Manual { identity, .. } = &mut m.source {
        *identity = Some(key.into());
    }
    assert_eq!(
        ssh_inv(&m, &[]).unwrap().args,
        ["-p", "22", "-i", key, "box.example.com"]
    );
}

#[test]
fn ssh_ec2_uses_matching_alias() {
    let mut inst = ec2("i-0123abcd", "us-east-1", "prod", SsmStatus::NotManaged);
    inst.addresses.private_ip = Some("10.1.2.3".into());
    let mut alias = ssh_host("bastion");
    alias.addresses.private_ip = Some("10.1.2.3".into());
    assert_eq!(ssh_inv(&inst, &[alias]).unwrap().args, ["bastion"]);
}

#[test]
fn injection_rejected() {
    let bad_ec2 = [
        ec2("i-0123abcd;rm", "us-east-1", "prod", SsmStatus::Online),
        ec2("i-0123abcd", "us-east-1 --x", "prod", SsmStatus::Online),
        ec2("i-0123abcd", "us-east-1", "--debug", SsmStatus::Online),
        ec2("i-0123abcd", "us-east-1", "a b", SsmStatus::Online),
    ];
    for h in &bad_ec2 {
        assert!(ssm_inv(h).is_err(), "{:?}", h.source);
    }
    let mut bad_ssh = vec![
        manual("-oProxyCommand=evil", None, 22),
        manual("host", Some("-oProxyCommand=evil"), 22),
        manual("host", Some("a@b"), 22),
        manual("ho st", None, 22),
        manual("host\n", None, 22),
        manual("host", None, 0),
    ];
    let mut alias = ssh_host("ok");
    alias.source = HostSource::SshConfig {
        alias: "-oProxyCommand=evil".into(),
    };
    bad_ssh.push(alias);
    let mut rel_identity = manual("host", None, 22);
    if let HostSource::Manual { identity, .. } = &mut rel_identity.source {
        *identity = Some("-oProxyCommand=x".into());
    }
    bad_ssh.push(rel_identity);
    for h in &bad_ssh {
        assert!(ssh_inv(h, &[]).is_err(), "{:?}", h.source);
    }
    // Bad host id, relative program, SSM on a non-EC2 host, SSM without a session.
    let mut bad_id = ssh_host("ok");
    bad_id.id = "ssh:-x".into();
    assert!(ssh_inv(&bad_id, &[]).is_err());
    assert!(invocation(ConnectMethod::Ssh, "ssh".as_ref(), &ssh_host("ok"), &[], None).is_err());
    assert!(ssm_inv(&ssh_host("ok")).is_err());
    let inst = ec2("i-0123abcd", "us-east-1", "prod", SsmStatus::Online);
    assert!(invocation(ConnectMethod::SsmShell, PLUGIN.as_ref(), &inst, &[], None).is_err());
}

#[test]
fn default_methods() {
    assert_eq!(
        default_method(&ssh_host("a"), &[], ConnectMethod::SshOverSsm),
        Some(ConnectMethod::Ssh)
    );
    assert_eq!(
        default_method(&manual("h", None, 22), &[], ConnectMethod::SshOverSsm),
        Some(ConnectMethod::Ssh)
    );
    let online = ec2("i-0123abcd", "us-east-1", "p", SsmStatus::Online);
    assert_eq!(
        default_method(&online, &[], ConnectMethod::SshOverSsm),
        Some(ConnectMethod::SshOverSsm)
    );
    assert_eq!(
        default_method(&online, &[], ConnectMethod::SsmShell),
        Some(ConnectMethod::SsmShell)
    );
    let dir = tempfile::tempdir().unwrap();
    let store = crate::store::Store::open(dir.path()).unwrap();
    assert_eq!(ec2_method(&store).unwrap(), ConnectMethod::SshOverSsm);
    store.set_setting(EC2_METHOD_SETTING, "SsmShell").unwrap();
    assert_eq!(ec2_method(&store).unwrap(), ConnectMethod::SsmShell);
    let mut offline = ec2("i-0123abcd", "us-east-1", "p", SsmStatus::ConnectionLost);
    assert_eq!(default_method(&offline, &[], ConnectMethod::SshOverSsm), None);
    assert_eq!(
        default_method(&offline, &[ssh_host("i-0123abcd")], ConnectMethod::SshOverSsm),
        Some(ConnectMethod::Ssh)
    );
    offline.addresses.public_dns = Some("ec2-1-2-3-4.compute.amazonaws.com".into());
    let mut by_dns = ssh_host("web-prod");
    by_dns.addresses.public_dns = offline.addresses.public_dns.clone();
    assert_eq!(
        default_method(&offline, &[by_dns], ConnectMethod::SshOverSsm),
        Some(ConnectMethod::Ssh)
    );
}

#[test]
fn redacted_display_quotes() {
    let inv = ssm_inv(&ec2("i-0123abcd", "us-east-1", "prod", SsmStatus::Online)).unwrap();
    let tail = " AWS_SSM_START_SESSION_RESPONSE us-east-1 StartSession prod '{\"Target\":\"i-0123abcd\"}' \
                https://ssm.us-east-1.amazonaws.com";
    let r = inv.redacted();
    assert!(r.starts_with("AWS_SSM_START_SESSION_RESPONSE=<redacted> "), "{r}");
    assert!(r.ends_with(tail), "{r}");
    #[cfg(not(windows))]
    assert_eq!(
        r,
        format!("AWS_SSM_START_SESSION_RESPONSE=<redacted> {PLUGIN}{tail}")
    );
}
