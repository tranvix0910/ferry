use super::*;
use ferry_core::inventory::search::fake_hosts;
use ferry_core::model::Addresses;
use std::time::SystemTime;

#[derive(Default)]
struct Recorder(Mutex<Vec<CoreEvent>>);
impl EventListener for Recorder {
    fn on_event(&self, event: CoreEvent) {
        lock(&self.0).push(event);
    }
}

fn ssh_host(alias: &str) -> Host {
    Host {
        id: format!("ssh:{alias}"),
        name: alias.into(),
        source: HostSource::SshConfig { alias: alias.into() },
        addresses: Addresses::default(),
        tags: Vec::new(),
        state: HostState::Unknown,
        ssm: SsmStatus::NotManaged,
        os: HostOs::Unknown,
        last_seen: SystemTime::now(),
    }
}

/// A core over a temp store holding 3 fake EC2 hosts and `ssh:bastion`.
fn core() -> (tempfile::TempDir, Arc<Recorder>, Arc<FerryCore>) {
    let dir = tempfile::tempdir().unwrap();
    {
        let mut s = Store::open(dir.path()).unwrap();
        s.replace_hosts("aws:", &fake_hosts(3)).unwrap();
        s.replace_hosts("ssh:", &[ssh_host("bastion")]).unwrap();
        s.record_connect("ssh:bastion", ConnectMethod::Ssh).unwrap();
    }
    let rec = Arc::new(Recorder::default());
    let core = FerryCore::open(rec.clone(), dir.path()).unwrap();
    (dir, rec, core)
}

#[test]
fn search_filter_and_recent() {
    let (_d, _r, core) = core();
    assert_eq!(core.search(String::new(), HostFilter::All, 10).len(), 4);
    let ssh = core.search(String::new(), HostFilter::Ssh, 10);
    assert_eq!(ssh.len(), 1);
    assert_eq!(ssh[0].kind, HostKind::Ssh);
    assert_eq!(core.search(String::new(), HostFilter::Ec2, 2).len(), 2);
    assert_eq!(
        core.search("bast".into(), HostFilter::All, 10)[0].id,
        "ssh:bastion"
    );
    assert_eq!(
        core.search(String::new(), HostFilter::Recent, 10)[0].id,
        "ssh:bastion"
    );
    assert_eq!(core.recent_hosts(5)[0].id, "ssh:bastion");
}

#[test]
fn host_detail_maps_fields() {
    let (_d, _r, core) = core();
    let id = fake_hosts(1)[0].id.clone();
    let d = core.host_detail(id).unwrap();
    assert_eq!(d.summary.kind, HostKind::Ec2);
    assert_eq!(d.account_id.as_deref(), Some("123456789012"));
    assert_eq!(d.default_method, Some(ConnectMethod::SshOverSsm));
    assert!(d.tags.iter().any(|t| t.key == "env"));
    assert!(core.host_detail("ssh:nope".into()).is_none());
}

#[test]
fn connect_command_is_redacted() {
    let (_d, _r, core) = core();
    let id = fake_hosts(1)[0].id.clone();
    match core.connect_command(id.clone(), None) {
        Ok(cmd) => {
            assert!(
                cmd.starts_with("AWS_SSM_START_SESSION_RESPONSE=<redacted> "),
                "{cmd}"
            );
            assert!(!cmd.contains("<token>"));
        }
        Err(FfiError::MissingBinary { .. }) => {} // plugin not installed on this machine
        Err(e) => panic!("{e}"),
    }
    if ferry_platform::Current.find_binary(BinaryKind::Ssh).is_some() {
        let cmd = core.connect_command("ssh:bastion".into(), None).unwrap();
        assert!(cmd.ends_with(" bastion") && cmd.contains("ssh"), "{cmd}");
    }
    assert!(matches!(
        core.connect_command("ssh:bastion".into(), Some(ConnectMethod::SsmShell)),
        Err(FfiError::Invalid { .. })
    ));
    assert!(matches!(
        core.connect_command("ssh:-oProxyCommand=x".into(), None),
        Err(FfiError::Invalid { .. })
    ));
    assert!(matches!(
        core.connect_command("ssh:gone".into(), None),
        Err(FfiError::UnknownHost { .. })
    ));
}

#[test]
fn settings_round_trip() {
    let (_d, _r, core) = core();
    assert_eq!(core.setting("terminal".into()).unwrap(), None);
    core.set_setting("terminal".into(), "TerminalApp".into()).unwrap();
    assert_eq!(
        core.setting("terminal".into()).unwrap().as_deref(),
        Some("TerminalApp")
    );
}

#[test]
fn errors_map_to_ffi() {
    let e: FfiError = CoreError::SsoExpired { profile: "p".into() }.into();
    assert_eq!(e, FfiError::SsoExpired { profile: "p".into() });
    let info = error_info(&CoreError::Aws {
        code: "Throttling".into(),
        message: "m".into(),
    });
    assert_eq!(info.code, "Throttling");
}

#[tokio::test]
async fn refresh_unknown_profile_is_rejected() {
    let (_d, rec, core) = core();
    let r = core
        .clone()
        .refresh(RefreshScope::Aws {
            profiles: vec!["ferry-test-no-such-profile".into()],
        })
        .await;
    assert!(matches!(
        r,
        Err(FfiError::Invalid { .. }) | Err(FfiError::AwsConfig { .. })
    ));
    assert!(lock(&rec.0).is_empty());
}

#[tokio::test]
async fn hello_ping_and_callback() {
    let (_d, rec, core) = core();
    assert_eq!(core.hello("Ferry".into()).unwrap(), "Hello, Ferry!");
    assert_eq!(*lock(&rec.0), vec![CoreEvent::HostsChanged]);
    assert!(matches!(core.hello(String::new()), Err(FfiError::Invalid { .. })));
    assert_eq!(core.ping(1).await, "pong after 1 ms");
    core.shutdown().await;
}
