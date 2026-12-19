//! Favorites, groups, manual hosts, history and config export/import across the FFI (issues #33, #36).

use std::path::PathBuf;
use std::time::UNIX_EPOCH;

use ferry_core::export;
use ferry_core::library::{self, Group};

use crate::{ConnectMethod, CoreEvent, FerryCore, FfiError, lock};

#[uniffi::remote(Record)]
pub struct Group {
    pub id: String,
    pub name: String,
    pub host_ids: Vec<String>,
}

/// A host the user typed in. `id` is `manual:<uuid>`, empty when creating one.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ManualHost {
    pub id: String,
    pub name: String,
    pub hostname: String,
    pub user: Option<String>,
    pub port: u16,
    /// Absolute path of the private key file.
    pub identity: Option<String>,
}

impl From<library::ManualHost> for ManualHost {
    fn from(m: library::ManualHost) -> Self {
        Self {
            id: m.id,
            name: m.name,
            hostname: m.hostname,
            user: m.user,
            port: m.port,
            identity: m.identity.map(|p| p.to_string_lossy().into_owned()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct HistoryEntry {
    pub host_id: String,
    /// `None` for connects recorded before v0.3.
    pub method: Option<ConnectMethod>,
    pub at_unix: i64,
}

impl FerryCore {
    /// Rebuilds the inventory (hosts, search boost) and tells the shell.
    fn changed(&self) -> Result<(), FfiError> {
        self.reload()?;
        self.listener.on_event(CoreEvent::HostsChanged);
        Ok(())
    }
}

#[uniffi::export]
impl FerryCore {
    /// Favorite host ids, sorted.
    pub fn favorites(&self) -> Result<Vec<String>, FfiError> {
        Ok(lock(&self.store).favorites()?)
    }

    /// Flips the favorite flag; returns the new state. Favorites rank above recent hosts in search.
    pub fn toggle_favorite(&self, id: String) -> Result<bool, FfiError> {
        let on = lock(&self.store).toggle_favorite(&id)?;
        self.changed()?;
        Ok(on)
    }

    /// Groups sorted by name.
    pub fn groups(&self) -> Result<Vec<Group>, FfiError> {
        Ok(lock(&self.store).groups()?)
    }

    pub fn create_group(&self, name: String) -> Result<Group, FfiError> {
        Ok(lock(&self.store).create_group(&name)?)
    }

    pub fn rename_group(&self, id: String, name: String) -> Result<(), FfiError> {
        Ok(lock(&self.store).rename_group(&id, &name)?)
    }

    pub fn delete_group(&self, id: String) -> Result<(), FfiError> {
        Ok(lock(&self.store).delete_group(&id)?)
    }

    pub fn add_to_group(&self, group_id: String, host_id: String) -> Result<(), FfiError> {
        Ok(lock(&self.store).set_group_member(&group_id, &host_id, true)?)
    }

    pub fn remove_from_group(&self, group_id: String, host_id: String) -> Result<(), FfiError> {
        Ok(lock(&self.store).set_group_member(&group_id, &host_id, false)?)
    }

    /// Manual hosts sorted by name. They also appear in `search` and `host_detail`.
    pub fn manual_hosts(&self) -> Result<Vec<ManualHost>, FfiError> {
        Ok(lock(&self.store)
            .manual_hosts()?
            .into_iter()
            .map(Into::into)
            .collect())
    }

    /// Validates and saves; an empty `id` creates a new host. Returns the saved host.
    pub fn save_manual_host(&self, host: ManualHost) -> Result<ManualHost, FfiError> {
        let m = library::ManualHost {
            id: host.id,
            name: host.name,
            hostname: host.hostname,
            user: host.user.filter(|u| !u.is_empty()),
            port: host.port,
            identity: host.identity.filter(|p| !p.is_empty()).map(PathBuf::from),
        };
        let saved = lock(&self.store).save_manual_host(&m)?;
        self.changed()?;
        Ok(saved.into())
    }

    /// Deletes the host and removes it from favorites and groups.
    pub fn delete_manual_host(&self, id: String) -> Result<(), FfiError> {
        lock(&self.store).delete_manual_host(&id)?;
        self.changed()
    }

    /// Connect events, newest first.
    pub fn history(&self, limit: u32) -> Result<Vec<HistoryEntry>, FfiError> {
        Ok(lock(&self.store)
            .history(limit as usize)?
            .into_iter()
            .map(|e| HistoryEntry {
                host_id: e.host_id,
                method: e.method,
                at_unix: e.at.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64),
            })
            .collect())
    }

    /// JSON with tunnel presets, favorites, groups, manual hosts and settings. Never credentials.
    pub fn export_config(&self) -> Result<String, FfiError> {
        Ok(export::export_config(&lock(&self.store))?)
    }

    /// Validates the whole document first; nothing changes on error. `merge = false` replaces.
    /// Stop running tunnels before a replacing import.
    pub fn import_config(&self, json: String, merge: bool) -> Result<(), FfiError> {
        export::import_config(&lock(&self.store), &json, merge)?;
        self.changed()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{EventListener, HostFilter};
    use ferry_core::inventory::search::fake_hosts;
    use ferry_core::store::Store;
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    struct Recorder(Mutex<Vec<CoreEvent>>);
    impl EventListener for Recorder {
        fn on_event(&self, event: CoreEvent) {
            lock(&self.0).push(event);
        }
    }

    fn core() -> (tempfile::TempDir, Arc<Recorder>, Arc<FerryCore>) {
        let dir = tempfile::tempdir().unwrap();
        let rec = Arc::new(Recorder::default());
        let core = FerryCore::open(rec.clone(), dir.path()).unwrap();
        (dir, rec, core)
    }

    fn manual() -> ManualHost {
        ManualHost {
            id: String::new(),
            name: "lab-box".into(),
            hostname: "10.0.0.9".into(),
            user: Some(String::new()),
            port: 2200,
            identity: Some(String::new()),
        }
    }

    #[test]
    fn manual_host_is_searchable_and_detailed() {
        let (_d, rec, core) = core();
        let m = core.save_manual_host(manual()).unwrap();
        assert!(m.id.starts_with("manual:"));
        assert_eq!(
            (m.user.clone(), m.identity.clone()),
            (None, None),
            "empty means unset"
        );
        assert!(lock(&rec.0).contains(&CoreEvent::HostsChanged));
        let hits = core.search("lab".into(), HostFilter::All, 10);
        assert_eq!(hits[0].id, m.id);
        assert_eq!(core.host_detail(m.id.clone()).unwrap().port, Some(2200));
        assert_eq!(core.manual_hosts().unwrap(), std::slice::from_ref(&m));

        core.delete_manual_host(m.id.clone()).unwrap();
        assert!(core.host_detail(m.id).is_none());
        let mut bad = manual();
        bad.hostname = "-oProxyCommand=x".into();
        assert!(matches!(
            core.save_manual_host(bad),
            Err(FfiError::Invalid { .. })
        ));
    }

    #[test]
    fn favorites_rank_above_recent() {
        let dir = tempfile::tempdir().unwrap();
        let hosts = fake_hosts(5);
        {
            let mut s = Store::open(dir.path()).unwrap();
            s.replace_hosts("aws:", &hosts).unwrap();
            s.record_connect(&hosts[3].id, ConnectMethod::Ssh).unwrap();
        }
        let core = FerryCore::open(Arc::new(Recorder::default()), dir.path()).unwrap();
        let first = |q: &str| core.search(q.into(), HostFilter::All, 5)[0].id.clone();
        assert_eq!(first(""), hosts[3].id);
        assert!(core.toggle_favorite(hosts[1].id.clone()).unwrap());
        assert_eq!(first(""), hosts[1].id, "favorite beats recent");
        assert_eq!(core.search(String::new(), HostFilter::All, 5)[1].id, hosts[3].id);
        assert_eq!(core.favorites().unwrap(), [hosts[1].id.clone()]);
        // Recent filter and recent_hosts still read history only.
        assert_eq!(core.recent_hosts(5)[0].id, hosts[3].id);
        assert!(!core.toggle_favorite(hosts[1].id.clone()).unwrap());
        assert_eq!(first(""), hosts[3].id);
    }

    #[test]
    fn groups_and_history() {
        let (_d, _r, core) = core();
        let g = core.create_group("Prod".into()).unwrap();
        core.add_to_group(g.id.clone(), "ssh:web".into()).unwrap();
        core.rename_group(g.id.clone(), "Production".into()).unwrap();
        assert_eq!(core.groups().unwrap()[0].host_ids, ["ssh:web"]);
        core.remove_from_group(g.id.clone(), "ssh:web".into()).unwrap();
        assert!(core.groups().unwrap()[0].host_ids.is_empty());
        core.delete_group(g.id).unwrap();
        assert!(core.groups().unwrap().is_empty());

        lock(&core.store)
            .record_connect("ssh:web", ConnectMethod::Ssh)
            .unwrap();
        let h = core.history(10).unwrap();
        assert_eq!(h[0].host_id, "ssh:web");
        assert_eq!(h[0].method, Some(ConnectMethod::Ssh));
        assert!(h[0].at_unix > 0);
    }

    #[test]
    fn export_import_round_trip() {
        let (_a, _r, a) = core();
        let m = a.save_manual_host(manual()).unwrap();
        a.toggle_favorite(m.id.clone()).unwrap();
        a.set_setting("terminal".into(), "Ghostty".into()).unwrap();
        a.set_setting("sso_token".into(), "x".into()).unwrap();
        let json = a.export_config().unwrap();
        assert!(!json.contains("sso_token"));

        let (_b, rec, b) = core();
        b.import_config(json, false).unwrap();
        assert!(lock(&rec.0).contains(&CoreEvent::HostsChanged));
        assert_eq!(b.manual_hosts().unwrap(), std::slice::from_ref(&m));
        assert_eq!(b.favorites().unwrap(), std::slice::from_ref(&m.id));
        assert_eq!(b.search("lab".into(), HostFilter::All, 1)[0].id, m.id);
        assert_eq!(b.setting("terminal".into()).unwrap().as_deref(), Some("Ghostty"));
        assert!(matches!(
            b.import_config("{\"schema_version\":99}".into(), true),
            Err(FfiError::Invalid { .. })
        ));
    }
}
