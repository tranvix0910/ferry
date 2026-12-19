//! The user's own host library (docs/PLAN.md §4.8): favorites, groups and manual hosts.
//! Connect history lives in `Store::record_connect` / `Store::history`.
//!
//! Manual hosts are kept in `manual_hosts` and mirrored into `hosts_cache` under `manual:`, so
//! search, refresh results and connect see them like any other host. Refresh never touches `manual:`.

use std::path::PathBuf;
use std::time::SystemTime;

use rusqlite::{OptionalExtension, params};

use crate::CoreError;
use crate::model::{Addresses, Host, HostId, HostOs, HostSource, HostState, SsmStatus};
use crate::store::{Store, err};
use crate::{connect, tunnel, validate};

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    /// UUID.
    pub id: String,
    pub name: String,
    /// Member host ids, sorted. A member need not be in the cache (e.g. a host not scanned yet).
    pub host_ids: Vec<HostId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManualHost {
    /// `manual:<uuid>`; empty when saving a new host.
    pub id: HostId,
    pub name: String,
    pub hostname: String,
    pub user: Option<String>,
    pub port: u16,
    /// Absolute path of the private key file. The key itself is never stored.
    pub identity: Option<PathBuf>,
}

fn invalid(field: &'static str, value: &str) -> CoreError {
    CoreError::Invalid {
        field,
        value: value.to_owned(),
    }
}

/// Display names of groups and manual hosts: 1–100 chars, not blank, no control chars.
pub fn check_name(s: &str) -> Result<&str, CoreError> {
    let ok = !s.trim().is_empty() && s.chars().count() <= 100 && !s.chars().any(char::is_control);
    if ok { Ok(s) } else { Err(invalid("name", s)) }
}

/// A bare UUID (group ids).
pub fn check_uuid(s: &str) -> Result<&str, CoreError> {
    validate::host_id(&format!("manual:{s}")).map_err(|_| invalid("id", s))?;
    Ok(s)
}

/// Every field of a manual host reaches the `ssh` command line; check them the way `connect` will.
pub fn check_manual(m: &ManualHost) -> Result<(), CoreError> {
    if !m.id.starts_with("manual:") {
        return Err(invalid("host id", &m.id));
    }
    validate::host_id(&m.id)?;
    check_name(&m.name)?;
    validate::port(m.port.into())?;
    let host = manual_to_host(m);
    // `ssh -p <port> [-i <identity>] [user@]host`; fails on bad hostname, user or identity.
    connect::invocation(
        connect::ConnectMethod::Ssh,
        &std::env::temp_dir().join("ssh"),
        &host,
        &[],
        None,
    )?;
    Ok(())
}

fn manual_to_host(m: &ManualHost) -> Host {
    Host {
        id: m.id.clone(),
        name: m.name.clone(),
        source: HostSource::Manual {
            hostname: m.hostname.clone(),
            user: m.user.clone(),
            port: m.port,
            identity: m.identity.clone(),
        },
        addresses: Addresses::default(),
        tags: Vec::new(),
        state: HostState::Unknown,
        ssm: SsmStatus::NotManaged,
        os: HostOs::Unknown,
        last_seen: SystemTime::now(),
    }
}

impl Store {
    pub fn favorites(&self) -> Result<Vec<HostId>, CoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT host_id FROM favorites ORDER BY host_id")
            .map_err(err)?;
        let rows = stmt.query_map([], |r| r.get(0)).map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)
    }

    pub fn set_favorite(&self, host_id: &str, on: bool) -> Result<(), CoreError> {
        validate::host_id(host_id)?;
        let sql = if on {
            "INSERT OR IGNORE INTO favorites VALUES (?1)"
        } else {
            "DELETE FROM favorites WHERE host_id = ?1"
        };
        self.conn.execute(sql, [host_id]).map(drop).map_err(err)
    }

    /// Flips the favorite flag; returns the new state.
    pub fn toggle_favorite(&self, host_id: &str) -> Result<bool, CoreError> {
        let on = !self.favorites()?.iter().any(|f| f == host_id);
        self.set_favorite(host_id, on)?;
        Ok(on)
    }

    /// Groups sorted by name, members sorted by id.
    pub fn groups(&self) -> Result<Vec<Group>, CoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, name FROM groups ORDER BY name, id")
            .map_err(err)?;
        let mut groups: Vec<Group> = stmt
            .query_map([], |r| {
                Ok(Group {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    host_ids: Vec::new(),
                })
            })
            .map_err(err)?
            .collect::<Result<_, _>>()
            .map_err(err)?;
        let mut stmt = self
            .conn
            .prepare("SELECT host_id FROM group_members WHERE group_id = ?1 ORDER BY host_id")
            .map_err(err)?;
        for g in &mut groups {
            g.host_ids = stmt
                .query_map([&g.id], |r| r.get(0))
                .map_err(err)?
                .collect::<Result<_, _>>()
                .map_err(err)?;
        }
        Ok(groups)
    }

    pub fn create_group(&self, name: &str) -> Result<Group, CoreError> {
        let g = Group {
            id: tunnel::new_id(),
            name: check_name(name)?.to_owned(),
            host_ids: Vec::new(),
        };
        self.conn
            .execute("INSERT INTO groups VALUES (?1, ?2)", [&g.id, &g.name])
            .map_err(err)?;
        Ok(g)
    }

    pub fn rename_group(&self, id: &str, name: &str) -> Result<(), CoreError> {
        check_name(name)?;
        let n = self
            .conn
            .execute("UPDATE groups SET name = ?2 WHERE id = ?1", [id, name])
            .map_err(err)?;
        if n == 0 {
            return Err(invalid("group", id));
        }
        Ok(())
    }

    pub fn delete_group(&self, id: &str) -> Result<(), CoreError> {
        self.atomic(|| {
            self.conn
                .execute("DELETE FROM group_members WHERE group_id = ?1", [id])
                .map_err(err)?;
            self.conn
                .execute("DELETE FROM groups WHERE id = ?1", [id])
                .map(drop)
                .map_err(err)
        })
    }

    /// Adds (`member = true`) or removes a host from a group. Adding twice is a no-op.
    pub fn set_group_member(&self, group_id: &str, host_id: &str, member: bool) -> Result<(), CoreError> {
        validate::host_id(host_id)?;
        if member {
            let exists = self
                .conn
                .query_row("SELECT 1 FROM groups WHERE id = ?1", [group_id], |_| Ok(()))
                .optional()
                .map_err(err)?;
            if exists.is_none() {
                return Err(invalid("group", group_id));
            }
        }
        let sql = if member {
            "INSERT OR IGNORE INTO group_members VALUES (?1, ?2)"
        } else {
            "DELETE FROM group_members WHERE group_id = ?1 AND host_id = ?2"
        };
        self.conn.execute(sql, [group_id, host_id]).map(drop).map_err(err)
    }

    pub fn manual_hosts(&self) -> Result<Vec<ManualHost>, CoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, name, hostname, user, port, identity FROM manual_hosts ORDER BY name, id")
            .map_err(err)?;
        let rows = stmt
            .query_map([], |r| {
                Ok(ManualHost {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    hostname: r.get(2)?,
                    user: r.get(3)?,
                    port: r.get(4)?,
                    identity: r.get::<_, Option<String>>(5)?.map(PathBuf::from),
                })
            })
            .map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)
    }

    /// Validates and saves; an empty `id` creates a new host. Returns the saved host.
    pub fn save_manual_host(&self, host: &ManualHost) -> Result<ManualHost, CoreError> {
        let mut m = host.clone();
        if m.id.is_empty() {
            m.id = format!("manual:{}", tunnel::new_id());
        }
        check_manual(&m)?;
        self.atomic(|| {
            self.conn
                .execute(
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
            self.sync_manual_cache()
        })?;
        Ok(m)
    }

    /// Deletes the host and drops it from favorites and groups. History is kept.
    pub fn delete_manual_host(&self, id: &str) -> Result<(), CoreError> {
        self.atomic(|| {
            for sql in [
                "DELETE FROM manual_hosts WHERE id = ?1",
                "DELETE FROM favorites WHERE host_id = ?1",
                "DELETE FROM group_members WHERE host_id = ?1",
            ] {
                self.conn.execute(sql, [id]).map_err(err)?;
            }
            self.sync_manual_cache()
        })
    }

    /// Host ids for the search boost, strongest first: favorites, then the `recent` most recent hosts.
    pub fn boosted_hosts(&self, recent: usize) -> Result<Vec<HostId>, CoreError> {
        let mut ids = self.favorites()?;
        for id in self.recent_hosts(recent)? {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        Ok(ids)
    }

    /// Rewrites the `manual:` part of `hosts_cache` from `manual_hosts`.
    pub(crate) fn sync_manual_cache(&self) -> Result<(), CoreError> {
        let hosts: Vec<Host> = self.manual_hosts()?.iter().map(manual_to_host).collect();
        self.atomic(|| self.insert_hosts("manual:", &hosts))
    }
}
