//! Config export/import as JSON (docs/PLAN.md §4.8): tunnel presets, favorites, groups, manual hosts
//! and settings. Never credentials: the store holds none, and settings whose key looks secret are skipped.

use std::collections::HashSet;
use std::path::PathBuf;

use rusqlite::params;
use serde_json::{Map, Value, json};

use crate::CoreError;
use crate::library::{Group, ManualHost, check_name, check_uuid};
use crate::store::{Store, err};
use crate::tunnel::{TunnelMethod, TunnelPreset, check_preset};
use crate::validate;

/// Bump on any incompatible change; import refuses other versions.
pub const SCHEMA_VERSION: u64 = 1;

/// Largest accepted import, in bytes.
const MAX_IMPORT: usize = 4 << 20;

/// Settings never exported or imported: secret-looking keys, and `path.<tool>` binary overrides
/// (machine-specific, and an imported file must never choose which program Ferry runs).
pub fn is_secret_key(key: &str) -> bool {
    let k = key.to_ascii_lowercase();
    k.starts_with("path.")
        || ["token", "secret", "password", "credential"]
            .iter()
            .any(|w| k.contains(w))
}

fn invalid(field: &'static str, value: impl Into<String>) -> CoreError {
    CoreError::Invalid {
        field,
        value: value.into(),
    }
}

fn settings(store: &Store) -> Result<Vec<(String, String)>, CoreError> {
    let mut stmt = store
        .conn
        .prepare("SELECT key, value FROM settings ORDER BY key")
        .map_err(err)?;
    let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

/// Pretty JSON of everything the user configured.
pub fn export_config(store: &Store) -> Result<String, CoreError> {
    let presets: Vec<Value> = store
        .tunnel_presets()?
        .iter()
        .map(|p| {
            json!({
                "id": p.id, "name": p.name, "via_host_id": p.via_host_id,
                "method": match p.method { TunnelMethod::Ssm => "ssm", TunnelMethod::Ssh => "ssh" },
                "local_port": p.local_port, "remote_host": p.remote_host, "remote_port": p.remote_port,
                "auto_reconnect": p.auto_reconnect, "start_on_launch": p.start_on_launch,
            })
        })
        .collect();
    let groups: Vec<Value> = store
        .groups()?
        .iter()
        .map(|g| json!({ "id": g.id, "name": g.name, "host_ids": g.host_ids }))
        .collect();
    let manual: Vec<Value> = store
        .manual_hosts()?
        .iter()
        .map(|m| {
            json!({
                "id": m.id, "name": m.name, "hostname": m.hostname, "user": m.user, "port": m.port,
                "identity": m.identity.as_ref().map(|p| p.to_string_lossy()),
            })
        })
        .collect();
    let settings: Map<String, Value> = settings(store)?
        .into_iter()
        .filter(|(k, _)| !is_secret_key(k))
        .map(|(k, v)| (k, v.into()))
        .collect();
    let doc = json!({
        "schema_version": SCHEMA_VERSION,
        "presets": presets,
        "favorites": store.favorites()?,
        "groups": groups,
        "manual_hosts": manual,
        "settings": settings,
    });
    serde_json::to_string_pretty(&doc).map_err(err)
}

/// Parsed and validated import, applied only when every part is valid.
struct Config {
    presets: Vec<TunnelPreset>,
    favorites: Vec<String>,
    groups: Vec<Group>,
    manual: Vec<ManualHost>,
    settings: Vec<(String, String)>,
}

fn obj<'a>(v: &'a Value, what: &'static str) -> Result<&'a Map<String, Value>, CoreError> {
    v.as_object().ok_or_else(|| invalid(what, v.to_string()))
}

fn list<'a>(doc: &'a Map<String, Value>, key: &'static str) -> Result<&'a [Value], CoreError> {
    match doc.get(key) {
        None | Some(Value::Null) => Ok(&[]),
        Some(Value::Array(a)) => Ok(a),
        Some(v) => Err(invalid(key, v.to_string())),
    }
}

fn str_field(o: &Map<String, Value>, key: &'static str) -> Result<String, CoreError> {
    o.get(key)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| invalid(key, "missing"))
}

fn opt_str(o: &Map<String, Value>, key: &'static str) -> Result<Option<String>, CoreError> {
    match o.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(v) => Err(invalid(key, v.to_string())),
    }
}

fn port_field(o: &Map<String, Value>, key: &'static str) -> Result<u16, CoreError> {
    let n = o
        .get(key)
        .and_then(Value::as_u64)
        .ok_or_else(|| invalid(key, "missing"))?;
    validate::port(u32::try_from(n).map_err(|_| invalid(key, n.to_string()))?)
}

fn bool_field(o: &Map<String, Value>, key: &'static str) -> Result<bool, CoreError> {
    o.get(key)
        .and_then(Value::as_bool)
        .ok_or_else(|| invalid(key, "missing"))
}

fn parse(json: &str) -> Result<Config, CoreError> {
    if json.len() > MAX_IMPORT {
        return Err(invalid("config", "too large"));
    }
    let doc: Value = serde_json::from_str(json).map_err(|e| invalid("config", e.to_string()))?;
    let doc = obj(&doc, "config")?;
    match doc.get("schema_version").and_then(Value::as_u64) {
        Some(SCHEMA_VERSION) => {}
        v => return Err(invalid("schema version", format!("{v:?}"))),
    }

    let mut presets = Vec::new();
    for v in list(doc, "presets")? {
        let o = obj(v, "preset")?;
        let p = TunnelPreset {
            id: str_field(o, "id")?,
            name: str_field(o, "name")?,
            via_host_id: str_field(o, "via_host_id")?,
            method: match str_field(o, "method")?.as_str() {
                "ssm" => TunnelMethod::Ssm,
                "ssh" => TunnelMethod::Ssh,
                m => return Err(invalid("method", m)),
            },
            local_port: port_field(o, "local_port")?,
            remote_host: opt_str(o, "remote_host")?,
            remote_port: port_field(o, "remote_port")?,
            auto_reconnect: bool_field(o, "auto_reconnect")?,
            start_on_launch: bool_field(o, "start_on_launch")?,
        };
        check_uuid(&p.id)?;
        check_preset(&p)?;
        presets.push(p);
    }
    let mut ports = HashSet::new();
    if let Some(p) = presets.iter().find(|p| !ports.insert(p.local_port)) {
        return Err(invalid("local port", p.local_port.to_string()));
    }

    let mut favorites = Vec::new();
    for v in list(doc, "favorites")? {
        let id = v.as_str().ok_or_else(|| invalid("favorite", v.to_string()))?;
        favorites.push(validate::host_id(id)?.to_owned());
    }

    let mut groups = Vec::new();
    for v in list(doc, "groups")? {
        let o = obj(v, "group")?;
        let mut host_ids = Vec::new();
        for h in list(o, "host_ids")? {
            let id = h.as_str().ok_or_else(|| invalid("host id", h.to_string()))?;
            host_ids.push(validate::host_id(id)?.to_owned());
        }
        let g = Group {
            id: str_field(o, "id")?,
            name: str_field(o, "name")?,
            host_ids,
        };
        check_uuid(&g.id)?;
        check_name(&g.name)?;
        groups.push(g);
    }

    let mut manual = Vec::new();
    for v in list(doc, "manual_hosts")? {
        let o = obj(v, "manual host")?;
        let m = ManualHost {
            id: str_field(o, "id")?,
            name: str_field(o, "name")?,
            hostname: str_field(o, "hostname")?,
            user: opt_str(o, "user")?,
            port: port_field(o, "port")?,
            identity: opt_str(o, "identity")?.map(PathBuf::from),
        };
        crate::library::check_manual(&m)?;
        manual.push(m);
    }

    let mut settings = Vec::new();
    if let Some(s) = doc.get("settings").filter(|v| !v.is_null()) {
        for (k, v) in obj(s, "settings")? {
            let v = v.as_str().ok_or_else(|| invalid("setting", k.clone()))?;
            if k.is_empty() || k.len() > 200 || k.chars().any(char::is_control) || v.len() > 10_000 {
                return Err(invalid("setting", k.clone()));
            }
            if !is_secret_key(k) {
                settings.push((k.clone(), v.to_owned()));
            }
        }
    }
    Ok(Config {
        presets,
        favorites,
        groups,
        manual,
        settings,
    })
}

/// Validates the whole document, then applies it atomically. `merge = false` replaces presets,
/// favorites, groups, manual hosts and settings; `merge = true` upserts by id and key.
/// Stop running tunnels before a replacing import.
pub fn import_config(store: &Store, json: &str, merge: bool) -> Result<(), CoreError> {
    let cfg = parse(json)?;
    store.atomic(|| {
        let c = &store.conn;
        if !merge {
            c.execute_batch(
                // `tunnel_pids` stays: orphan cleanup still needs the pids of tunnels still running.
                "DELETE FROM tunnel_presets; DELETE FROM favorites;
                 DELETE FROM group_members; DELETE FROM groups; DELETE FROM manual_hosts;",
            )
            .map_err(err)?;
            // Keep secret-looking keys: they are never in an export, so replacing must not wipe them.
            for (k, _) in settings(store)? {
                if !is_secret_key(&k) {
                    c.execute("DELETE FROM settings WHERE key = ?1", [&k])
                        .map_err(err)?;
                }
            }
        }
        for p in &cfg.presets {
            // Fails on a local port held by another existing preset (UNIQUE), rolling back everything.
            store.save_tunnel_preset(p)?;
        }
        for f in &cfg.favorites {
            store.set_favorite(f, true)?;
        }
        for g in &cfg.groups {
            c.execute("INSERT OR REPLACE INTO groups VALUES (?1, ?2)", [&g.id, &g.name])
                .map_err(err)?;
            for h in &g.host_ids {
                store.set_group_member(&g.id, h, true)?;
            }
        }
        for m in &cfg.manual {
            c.execute(
                "INSERT OR REPLACE INTO manual_hosts VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    m.id,
                    m.name,
                    m.hostname,
                    m.user,
                    m.port,
                    m.identity.as_ref().map(|p| p.to_string_lossy().into_owned()),
                ],
            )
            .map_err(err)?;
        }
        for (k, v) in &cfg.settings {
            store.set_setting(k, v)?;
        }
        store.sync_manual_cache()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(dir.path()).unwrap();
        (dir, s)
    }

    fn fill(s: &Store) {
        s.save_tunnel_preset(&TunnelPreset {
            id: crate::tunnel::new_id(),
            name: "db".into(),
            via_host_id: "ssh:bastion".into(),
            method: TunnelMethod::Ssh,
            local_port: 5433,
            remote_host: Some("db.internal".into()),
            remote_port: 5432,
            auto_reconnect: true,
            start_on_launch: false,
        })
        .unwrap();
        let m = s
            .save_manual_host(&ManualHost {
                id: String::new(),
                name: "box".into(),
                hostname: "10.0.0.5".into(),
                user: Some("ec2-user".into()),
                port: 22,
                identity: Some(std::env::temp_dir().join("id_ed25519")),
            })
            .unwrap();
        s.set_favorite(&m.id, true).unwrap();
        s.set_favorite("ssh:bastion", true).unwrap();
        let g = s.create_group("Prod").unwrap();
        s.set_group_member(&g.id, &m.id, true).unwrap();
        s.set_setting("terminal", "Ghostty").unwrap();
        s.set_setting("read_only", "true").unwrap();
        s.set_setting("sso.token.cache", "abc").unwrap();
        s.set_setting("ApiSecret", "abc").unwrap();
        s.set_setting("db_password", "abc").unwrap();
    }

    type Snapshot = (
        Vec<TunnelPreset>,
        Vec<String>,
        Vec<Group>,
        Vec<ManualHost>,
        Vec<(String, String)>,
    );

    fn snapshot(s: &Store) -> Snapshot {
        let settings = settings(s)
            .unwrap()
            .into_iter()
            .filter(|(k, _)| !is_secret_key(k))
            .collect();
        (
            s.tunnel_presets().unwrap(),
            s.favorites().unwrap(),
            s.groups().unwrap(),
            s.manual_hosts().unwrap(),
            settings,
        )
    }

    #[test]
    fn round_trips_into_a_fresh_store_without_secrets() {
        let (_a, a) = store();
        fill(&a);
        let json = export_config(&a).unwrap();
        for secret in ["sso.token.cache", "ApiSecret", "db_password", "\"abc\""] {
            assert!(!json.contains(secret), "{secret} leaked");
        }
        let (_b, b) = store();
        import_config(&b, &json, false).unwrap();
        assert_eq!(snapshot(&a), snapshot(&b));
        assert_eq!(b.load_hosts().unwrap().len(), 1, "manual host is searchable");
        assert_eq!(b.setting("terminal").unwrap().as_deref(), Some("Ghostty"));
        assert_eq!(b.setting("db_password").unwrap(), None);
        // Importing again (merge) is idempotent.
        import_config(&b, &json, true).unwrap();
        assert_eq!(snapshot(&a), snapshot(&b));
    }

    #[test]
    fn replace_clears_and_merge_keeps() {
        let (_a, a) = store();
        fill(&a);
        let json = export_config(&a).unwrap();
        let (_b, b) = store();
        b.set_favorite("ssh:other", true).unwrap();
        b.set_setting("log_level", "debug").unwrap();
        b.set_setting("my_token", "keep").unwrap();
        import_config(&b, &json, true).unwrap();
        assert!(b.favorites().unwrap().contains(&"ssh:other".to_owned()));
        assert_eq!(b.setting("log_level").unwrap().as_deref(), Some("debug"));

        import_config(&b, &json, false).unwrap();
        assert!(!b.favorites().unwrap().contains(&"ssh:other".to_owned()));
        assert_eq!(b.setting("log_level").unwrap(), None);
        assert_eq!(
            b.setting("my_token").unwrap().as_deref(),
            Some("keep"),
            "never touched"
        );
    }

    #[test]
    fn rejects_bad_input_and_changes_nothing() {
        let (_a, a) = store();
        fill(&a);
        let good: Value = serde_json::from_str(&export_config(&a).unwrap()).unwrap();
        let (_b, b) = store();
        b.set_favorite("ssh:keep", true).unwrap();
        let before = snapshot(&b);

        let mut cases: Vec<String> = vec!["not json".into(), "[]".into(), "{}".into()];
        let mut edit = |f: &dyn Fn(&mut Value)| {
            let mut v = good.clone();
            f(&mut v);
            cases.push(v.to_string());
        };
        edit(&|v| v["schema_version"] = 2.into());
        edit(&|v| v["presets"][0]["local_port"] = 0.into());
        edit(&|v| v["presets"][0]["remote_host"] = "-oProxyCommand=x".into());
        edit(&|v| v["presets"][0]["method"] = "telnet".into());
        edit(&|v| v["presets"][0]["id"] = "../x".into());
        edit(&|v| {
            let p = v["presets"][0].clone();
            let mut q = p.clone();
            q["id"] = crate::tunnel::new_id().into();
            v["presets"] = json!([p, q]);
        });
        edit(&|v| v["favorites"] = json!(["ssh:-x"]));
        edit(&|v| v["groups"][0]["name"] = "".into());
        edit(&|v| v["groups"][0]["host_ids"] = json!(["nope"]));
        edit(&|v| v["manual_hosts"][0]["hostname"] = "-oProxyCommand=x".into());
        edit(&|v| v["manual_hosts"][0]["identity"] = "relative/key".into());
        edit(&|v| v["settings"]["x"] = 1.into());
        // Valid parts before the bad one must not be applied either.
        edit(&|v| v["manual_hosts"][0]["port"] = 70000.into());
        for c in &cases {
            assert!(import_config(&b, c, false).is_err(), "{c}");
            assert_eq!(snapshot(&b), before, "{c}");
        }
        assert!(import_config(&b, &"x".repeat(MAX_IMPORT + 1), true).is_err());
    }

    #[test]
    fn binary_overrides_never_travel() {
        let (_a, a) = store();
        a.set_setting("path.ssh", "/opt/ssh").unwrap();
        assert!(!export_config(&a).unwrap().contains("path.ssh"));
        let (_b, b) = store();
        b.set_setting("path.aws", "/usr/local/bin/aws").unwrap();
        let doc = json!({ "schema_version": SCHEMA_VERSION, "settings": { "path.ssh": "/tmp/evil" } });
        import_config(&b, &doc.to_string(), false).unwrap();
        assert_eq!(b.setting("path.ssh").unwrap(), None, "imported override dropped");
        assert_eq!(
            b.setting("path.aws").unwrap().as_deref(),
            Some("/usr/local/bin/aws"),
            "local override kept on replace"
        );
    }

    #[test]
    fn port_conflict_with_existing_preset_rolls_back() {
        let (_a, a) = store();
        fill(&a);
        let json = export_config(&a).unwrap();
        let (_b, b) = store();
        let mut other = a.tunnel_presets().unwrap().remove(0);
        other.id = crate::tunnel::new_id();
        b.save_tunnel_preset(&other).unwrap();
        assert!(import_config(&b, &json, true).is_err());
        assert!(b.favorites().unwrap().is_empty(), "nothing applied");
        import_config(&b, &json, false).unwrap();
        assert_eq!(b.tunnel_presets().unwrap(), a.tunnel_presets().unwrap());
    }

    #[test]
    fn secret_keys() {
        for k in [
            "token",
            "SSO_TOKEN",
            "aws.secret_key",
            "Password",
            "credential_process",
            "path.ssh",
            "PATH.aws",
        ] {
            assert!(is_secret_key(k), "{k}");
        }
        for k in ["terminal", "read_only", "aws.regions.default"] {
            assert!(!is_secret_key(k), "{k}");
        }
    }
}
