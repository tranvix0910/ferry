use super::*;
use crate::connect::ConnectMethod;

fn store() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let s = Store::open(dir.path()).unwrap();
    (dir, s)
}

fn key_path() -> PathBuf {
    std::env::temp_dir().join("id_ed25519")
}

fn manual(name: &str) -> ManualHost {
    ManualHost {
        id: String::new(),
        name: name.into(),
        hostname: "10.0.0.5".into(),
        user: Some("ec2-user".into()),
        port: 2222,
        identity: Some(key_path()),
    }
}

#[test]
fn favorites_toggle_and_validate() {
    let (_d, s) = store();
    assert!(s.toggle_favorite("ssh:web").unwrap());
    assert!(s.toggle_favorite("ssh:db").unwrap());
    assert_eq!(s.favorites().unwrap(), ["ssh:db", "ssh:web"]);
    assert!(!s.toggle_favorite("ssh:web").unwrap());
    assert_eq!(s.favorites().unwrap(), ["ssh:db"]);
    s.set_favorite("ssh:db", true).unwrap();
    assert_eq!(s.favorites().unwrap().len(), 1, "idempotent");
    assert!(s.toggle_favorite("bad id").is_err());
}

#[test]
fn groups_crud_and_members() {
    let (_d, s) = store();
    let g = s.create_group("Prod").unwrap();
    assert!(check_uuid(&g.id).is_ok());
    s.set_group_member(&g.id, "ssh:web", true).unwrap();
    s.set_group_member(&g.id, "ssh:web", true).unwrap();
    s.set_group_member(&g.id, "ssh:db", true).unwrap();
    s.rename_group(&g.id, "Production").unwrap();
    let all = s.groups().unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].name, "Production");
    assert_eq!(all[0].host_ids, ["ssh:db", "ssh:web"]);

    s.set_group_member(&g.id, "ssh:web", false).unwrap();
    assert_eq!(s.groups().unwrap()[0].host_ids, ["ssh:db"]);

    assert!(s.create_group("  ").is_err());
    assert!(s.create_group("a\nb").is_err());
    assert!(s.rename_group("nope", "x").is_err());
    assert!(s.set_group_member("nope", "ssh:web", true).is_err());
    assert!(s.set_group_member(&g.id, "-oProxyCommand", true).is_err());

    s.delete_group(&g.id).unwrap();
    assert!(s.groups().unwrap().is_empty());
    let n: i64 = s
        .conn
        .query_row("SELECT COUNT(*) FROM group_members", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 0, "members go with the group");
}

#[test]
fn manual_hosts_round_trip_into_cache() {
    let (_d, mut s) = store();
    let m = s.save_manual_host(&manual("box")).unwrap();
    assert!(validate::host_id(&m.id).unwrap().starts_with("manual:"));
    assert_eq!(s.manual_hosts().unwrap(), std::slice::from_ref(&m));

    let cached = s.load_hosts().unwrap();
    assert_eq!(cached.len(), 1);
    assert_eq!(cached[0].id, m.id);
    assert!(matches!(&cached[0].source, HostSource::Manual { port: 2222, .. }));

    // Refresh replaces ssh:/aws: prefixes only; manual hosts survive.
    s.replace_hosts("ssh:", &[]).unwrap();
    assert_eq!(s.load_hosts().unwrap().len(), 1);

    let mut edit = m.clone();
    edit.name = "box2".into();
    edit.user = None;
    s.save_manual_host(&edit).unwrap();
    assert_eq!(s.manual_hosts().unwrap(), [edit.clone()]);
    assert_eq!(s.load_hosts().unwrap()[0].name, "box2");

    s.set_favorite(&m.id, true).unwrap();
    let g = s.create_group("g").unwrap();
    s.set_group_member(&g.id, &m.id, true).unwrap();
    s.record_connect(&m.id, ConnectMethod::Ssh).unwrap();
    s.delete_manual_host(&m.id).unwrap();
    assert!(s.manual_hosts().unwrap().is_empty());
    assert!(s.load_hosts().unwrap().is_empty());
    assert!(s.favorites().unwrap().is_empty());
    assert!(s.groups().unwrap()[0].host_ids.is_empty());
    assert_eq!(s.history(10).unwrap().len(), 1, "history is kept");
}

#[test]
fn manual_hosts_reject_command_line_tricks() {
    let (_d, s) = store();
    let bad = [
        ManualHost {
            hostname: "-oProxyCommand=evil".into(),
            ..manual("a")
        },
        ManualHost {
            hostname: "a b".into(),
            ..manual("a")
        },
        ManualHost {
            user: Some("-l".into()),
            ..manual("a")
        },
        ManualHost {
            user: Some("a@b".into()),
            ..manual("a")
        },
        ManualHost {
            port: 0,
            ..manual("a")
        },
        ManualHost {
            identity: Some(PathBuf::from("relative/key")),
            ..manual("a")
        },
        ManualHost {
            name: String::new(),
            ..manual("a")
        },
        ManualHost {
            id: "ssh:web".into(),
            ..manual("a")
        },
        ManualHost {
            id: "manual:not-a-uuid".into(),
            ..manual("a")
        },
    ];
    for m in bad {
        assert!(s.save_manual_host(&m).is_err(), "{m:?}");
    }
    assert!(s.manual_hosts().unwrap().is_empty());
}

#[test]
fn history_records_method_and_time() {
    let (_d, s) = store();
    let before = SystemTime::now() - std::time::Duration::from_secs(2);
    s.record_connect("ssh:a", ConnectMethod::Ssh).unwrap();
    s.record_connect("aws:123456789012:us-east-1:i-0123abcd", ConnectMethod::SsmShell)
        .unwrap();
    s.record_connect("ssh:a", ConnectMethod::Ssh).unwrap();
    let h = s.history(10).unwrap();
    assert_eq!(h.len(), 3);
    assert_eq!(h[0].host_id, "ssh:a");
    assert_eq!(h[0].method, Some(ConnectMethod::Ssh));
    assert_eq!(h[1].method, Some(ConnectMethod::SsmShell));
    assert!(h.iter().all(|e| e.at >= before));
    assert_eq!(
        s.recent_hosts(10).unwrap(),
        ["ssh:a", "aws:123456789012:us-east-1:i-0123abcd"],
        "recent reads history, each host once"
    );
}

#[test]
fn migration_keeps_old_history() {
    let dir = tempfile::tempdir().unwrap();
    {
        let c = rusqlite::Connection::open(dir.path().join("ferry.db")).unwrap();
        c.execute_batch(
            "CREATE TABLE history (host_id TEXT PRIMARY KEY, last_used INTEGER NOT NULL, use_count INTEGER NOT NULL);
             INSERT INTO history VALUES ('ssh:old', 100, 3), ('ssh:new', 200, 1);",
        )
        .unwrap();
        // A v2 database as far as migration 3 cares: it only rewrites `history`.
        c.pragma_update(None, "user_version", 2).unwrap();
    }
    let s = Store::open(dir.path()).unwrap();
    assert_eq!(s.recent_hosts(10).unwrap(), ["ssh:new", "ssh:old"]);
    let h = s.history(10).unwrap();
    assert_eq!(h[0].method, None);
    assert_eq!(
        h[0].at,
        std::time::UNIX_EPOCH + std::time::Duration::from_secs(200)
    );
}
