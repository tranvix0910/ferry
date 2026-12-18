use super::*;
use std::time::Instant;

fn host(i: usize) -> Host {
    let (id, source) = match i % 3 {
        0 => (
            format!("aws:123456789012:us-east-1:i-{i:08x}"),
            HostSource::Ec2 {
                profile: "default".into(),
                account_id: "123456789012".into(),
                region: "us-east-1".into(),
                instance_id: format!("i-{i:08x}"),
                vpc_id: Some("vpc-1".into()),
                subnet_id: None,
            },
        ),
        1 => (
            format!("ssh:host-{i}"),
            HostSource::SshConfig {
                alias: format!("host-{i}"),
            },
        ),
        _ => (
            format!("manual:{i:08x}-0000-0000-0000-000000000000"),
            HostSource::Manual {
                hostname: format!("10.0.0.{}", i % 255),
                user: Some("ec2-user".into()),
                port: 22,
                identity: Some(PathBuf::from("/Users/a b/.ssh/id_ed25519")),
            },
        ),
    };
    Host {
        id,
        name: format!("web-{i}"),
        source,
        addresses: Addresses {
            private_ip: Some(format!("10.0.{}.{}", i / 255, i % 255)),
            public_ip: None,
            public_dns: None,
        },
        tags: vec![("Name".into(), format!("web-{i}")), ("env".into(), "prod".into())],
        state: HostState::Running,
        ssm: SsmStatus::Online,
        os: HostOs::Linux,
        last_seen: time(1_700_000_000 + i as i64),
    }
}

#[test]
fn migrates_from_empty_and_reopens() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("Ferry data");
    let s = Store::open(&data).unwrap();
    let v: i64 = s
        .conn
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap();
    assert_eq!(v, MIGRATIONS.len() as i64);
    let mode: String = s
        .conn
        .pragma_query_value(None, "journal_mode", |r| r.get(0))
        .unwrap();
    assert_eq!(mode, "wal");
    s.set_setting("resolve_on_demand", "true").unwrap();
    drop(s);
    let s = Store::open(&data).unwrap();
    assert_eq!(s.setting("resolve_on_demand").unwrap().as_deref(), Some("true"));
    assert_eq!(s.setting("missing").unwrap(), None);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&data), 0o700);
        assert_eq!(mode(&data.join("ferry.db")), 0o600);
    }
}

#[test]
fn rejects_newer_db() {
    let dir = tempfile::tempdir().unwrap();
    drop(Store::open(dir.path()).unwrap());
    let c = Connection::open(dir.path().join("ferry.db")).unwrap();
    c.pragma_update(None, "user_version", 99).unwrap();
    drop(c);
    assert!(Store::open(dir.path()).is_err());
}

#[test]
fn hosts_round_trip_5000() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Store::open(dir.path()).unwrap();
    let mut hosts: Vec<Host> = (0..5000).map(host).collect();
    s.replace_hosts("", &hosts).unwrap();

    let t = Instant::now();
    let loaded = s.load_hosts().unwrap();
    let took = t.elapsed();
    hosts.sort_by(|a, b| a.name.cmp(&b.name));
    assert_eq!(loaded, hosts);
    // PLAN target is 300 ms in release; debug builds get headroom.
    let limit = if cfg!(debug_assertions) { 3000 } else { 300 };
    eprintln!("loaded 5000 hosts in {took:?}");
    assert!(took.as_millis() < limit, "load took {took:?}");
}

#[test]
fn replace_is_scoped_by_prefix() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Store::open(dir.path()).unwrap();
    s.replace_hosts("", &(0..6).map(host).collect::<Vec<_>>())
        .unwrap();
    s.replace_hosts("ssh:", &[]).unwrap();
    let left = s.load_hosts().unwrap();
    assert_eq!(left.len(), 4);
    assert!(left.iter().all(|h| !h.id.starts_with("ssh:")));
}

#[test]
fn scan_status_and_history() {
    let dir = tempfile::tempdir().unwrap();
    let s = Store::open(dir.path()).unwrap();
    s.set_scan_status("default/us-east-1", None).unwrap();
    s.set_scan_status("prod/eu-west-1", Some("AccessDenied")).unwrap();
    let st = s.scan_statuses().unwrap();
    assert_eq!(st.len(), 2);
    assert_eq!(st[1].error.as_deref(), Some("AccessDenied"));

    s.record_connect("ssh:a", ConnectMethod::Ssh).unwrap();
    s.record_connect("ssh:b", ConnectMethod::Ssh).unwrap();
    s.record_connect("ssh:b", ConnectMethod::Ssh).unwrap();
    assert_eq!(s.recent_hosts(10).unwrap(), ["ssh:b", "ssh:a"]);
    assert_eq!(s.recent_hosts(1).unwrap().len(), 1);
}
