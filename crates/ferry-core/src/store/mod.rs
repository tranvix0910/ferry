//! SQLite store: `ferry.db` in the platform data dir (docs/PLAN.md §4.8).
//! Never stores credentials, tokens, or private keys.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::CoreError;
use crate::connect::ConnectMethod;
use crate::model::{Addresses, Host, HostId, HostOs, HostSource, HostState, SsmStatus};

/// Numbered migrations; index + 1 is the `user_version` after it runs. Append only.
const MIGRATIONS: &[&str] = &[
    r#"
CREATE TABLE hosts_cache (
    id          TEXT PRIMARY KEY,
    name        TEXT NOT NULL,
    kind        TEXT NOT NULL,      -- ec2 | ssh | manual
    profile     TEXT, account_id TEXT, region TEXT, instance_id TEXT, vpc_id TEXT, subnet_id TEXT,
    alias       TEXT,
    hostname    TEXT, user TEXT, port INTEGER, identity TEXT,
    private_ip  TEXT, public_ip TEXT, public_dns TEXT,
    tags        TEXT NOT NULL,      -- JSON [[key, value], ...]
    state       TEXT NOT NULL,
    ssm         TEXT NOT NULL,
    os          TEXT NOT NULL,
    last_seen   INTEGER NOT NULL    -- unix seconds
);
CREATE TABLE scan_status (
    source      TEXT PRIMARY KEY,   -- e.g. "<profile>/<region>" or "ssh"
    error       TEXT,               -- NULL when the last scan succeeded
    updated_at  INTEGER NOT NULL
);
CREATE TABLE settings (
    key         TEXT PRIMARY KEY,
    value       TEXT NOT NULL
);
CREATE TABLE history (
    host_id     TEXT PRIMARY KEY,
    last_used   INTEGER NOT NULL,
    use_count   INTEGER NOT NULL
);
"#,
    r#"
CREATE TABLE tunnel_presets (
    id              TEXT PRIMARY KEY,   -- uuid
    name            TEXT NOT NULL,
    via_host_id     TEXT NOT NULL,
    method          TEXT NOT NULL,      -- ssm | ssh
    local_port      INTEGER NOT NULL UNIQUE,  -- always on 127.0.0.1
    remote_host     TEXT,
    remote_port     INTEGER NOT NULL,
    auto_reconnect  INTEGER NOT NULL,
    start_on_launch INTEGER NOT NULL
);
CREATE TABLE tunnel_pids (
    preset_id   TEXT PRIMARY KEY,
    pid         INTEGER NOT NULL,
    name        TEXT NOT NULL,      -- command name; orphans are killed only if pid and name match
    owner_pid   INTEGER NOT NULL    -- the Ferry process that started it
);
"#,
    r#"
CREATE TABLE favorites (
    host_id     TEXT PRIMARY KEY
);
CREATE TABLE groups (
    id          TEXT PRIMARY KEY,   -- uuid
    name        TEXT NOT NULL
);
CREATE TABLE group_members (
    group_id    TEXT NOT NULL,
    host_id     TEXT NOT NULL,
    PRIMARY KEY (group_id, host_id)
);
CREATE TABLE manual_hosts (
    id          TEXT PRIMARY KEY,   -- manual:<uuid>
    name        TEXT NOT NULL,
    hostname    TEXT NOT NULL,
    user        TEXT,
    port        INTEGER NOT NULL,
    identity    TEXT                -- path to a private key, never the key itself
);
-- One row per connect; rowid orders them. Rows from before v0.3 have no method.
CREATE TABLE history_events (
    host_id     TEXT NOT NULL,
    method      TEXT,               -- ssm | ssh | ssh-over-ssm
    at          INTEGER NOT NULL    -- unix seconds
);
INSERT INTO history_events (host_id, method, at)
    SELECT host_id, NULL, last_used FROM history ORDER BY last_used, use_count;
DROP TABLE history;
ALTER TABLE history_events RENAME TO history;
"#,
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanStatus {
    pub source: String,
    pub error: Option<String>,
    pub updated_at: SystemTime,
}

pub struct Store {
    pub(crate) conn: Connection,
}

pub(crate) fn err(e: impl std::fmt::Display) -> CoreError {
    CoreError::Storage(e.to_string())
}

fn secs(t: SystemTime) -> i64 {
    t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

fn time(s: i64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(s.max(0) as u64)
}

fn now() -> i64 {
    secs(SystemTime::now())
}

impl Store {
    /// Opens (creating if needed) `<data_dir>/ferry.db` and runs pending migrations.
    pub fn open(data_dir: &Path) -> Result<Self, CoreError> {
        let path = prepare_paths(data_dir).map_err(err)?;
        let conn = Connection::open(&path).map_err(err)?;
        conn.pragma_update(None, "journal_mode", "WAL").map_err(err)?;
        conn.pragma_update(None, "synchronous", "NORMAL").map_err(err)?;
        conn.busy_timeout(Duration::from_secs(5)).map_err(err)?;
        let mut store = Self { conn };
        store.migrate()?;
        Ok(store)
    }

    fn migrate(&mut self) -> Result<(), CoreError> {
        let version: i64 = self
            .conn
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .map_err(err)?;
        if version > MIGRATIONS.len() as i64 {
            return Err(err(format!("database version {version} is newer than this app")));
        }
        for (i, sql) in MIGRATIONS.iter().enumerate().skip(version as usize) {
            let tx = self.conn.transaction().map_err(err)?;
            tx.execute_batch(sql).map_err(err)?;
            tx.pragma_update(None, "user_version", i as i64 + 1)
                .map_err(err)?;
            tx.commit().map_err(err)?;
        }
        Ok(())
    }

    /// Runs `f` atomically. Savepoints nest, so `f` may call other `atomic` store methods.
    pub(crate) fn atomic<T>(&self, f: impl FnOnce() -> Result<T, CoreError>) -> Result<T, CoreError> {
        self.conn.execute_batch("SAVEPOINT ferry").map_err(err)?;
        match f() {
            Ok(v) => {
                self.conn.execute_batch("RELEASE ferry").map_err(err)?;
                Ok(v)
            }
            Err(e) => {
                let _ = self.conn.execute_batch("ROLLBACK TO ferry; RELEASE ferry");
                Err(e)
            }
        }
    }

    /// Replaces every cached host whose id starts with `id_prefix` (e.g. `aws:<account>:<region>:`, `ssh:`).
    pub fn replace_hosts(&mut self, id_prefix: &str, hosts: &[Host]) -> Result<(), CoreError> {
        self.atomic(|| self.insert_hosts(id_prefix, hosts))
    }

    pub(crate) fn insert_hosts(&self, id_prefix: &str, hosts: &[Host]) -> Result<(), CoreError> {
        let tx = &self.conn;
        // substr instead of LIKE: ids may contain `_`/`%`.
        tx.execute(
            "DELETE FROM hosts_cache WHERE substr(id, 1, length(?1)) = ?1",
            [id_prefix],
        )
        .map_err(err)?;
        {
            let mut ins = tx
                .prepare(
                    "INSERT OR REPLACE INTO hosts_cache VALUES
                     (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22)",
                )
                .map_err(err)?;
            for h in hosts {
                let (mut profile, mut account, mut region, mut instance, mut vpc, mut subnet) =
                    (None, None, None, None, None, None);
                let (mut alias, mut hostname, mut user, mut port, mut identity) =
                    (None, None, None, None, None);
                let kind = match &h.source {
                    HostSource::Ec2 {
                        profile: p,
                        account_id,
                        region: r,
                        instance_id,
                        vpc_id,
                        subnet_id,
                    } => {
                        (profile, account, region, instance) =
                            (Some(p), Some(account_id), Some(r), Some(instance_id));
                        (vpc, subnet) = (vpc_id.as_ref(), subnet_id.as_ref());
                        "ec2"
                    }
                    HostSource::SshConfig { alias: a } => {
                        alias = Some(a);
                        "ssh"
                    }
                    HostSource::Manual {
                        hostname: hn,
                        user: u,
                        port: p,
                        identity: i,
                    } => {
                        (hostname, user, port) = (Some(hn), u.as_ref(), Some(*p));
                        identity = i.as_ref().map(|p| p.to_string_lossy().into_owned());
                        "manual"
                    }
                };
                let tags = serde_json::to_string(&h.tags).map_err(err)?;
                ins.execute(params![
                    h.id,
                    h.name,
                    kind,
                    profile,
                    account,
                    region,
                    instance,
                    vpc,
                    subnet,
                    alias,
                    hostname,
                    user,
                    port,
                    identity,
                    h.addresses.private_ip,
                    h.addresses.public_ip,
                    h.addresses.public_dns,
                    tags,
                    format!("{:?}", h.state),
                    format!("{:?}", h.ssm),
                    format!("{:?}", h.os),
                    secs(h.last_seen),
                ])
                .map_err(err)?;
            }
        }
        Ok(())
    }

    pub fn load_hosts(&self) -> Result<Vec<Host>, CoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT * FROM hosts_cache ORDER BY name")
            .map_err(err)?;
        let rows = stmt.query_map([], row_to_host).map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)
    }

    /// Records the outcome of scanning one source. `error: None` means success.
    pub fn set_scan_status(&self, source: &str, error: Option<&str>) -> Result<(), CoreError> {
        self.conn
            .execute(
                "INSERT OR REPLACE INTO scan_status VALUES (?1, ?2, ?3)",
                params![source, error, now()],
            )
            .map(drop)
            .map_err(err)
    }

    pub fn scan_statuses(&self) -> Result<Vec<ScanStatus>, CoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT source, error, updated_at FROM scan_status ORDER BY source")
            .map_err(err)?;
        let rows = stmt
            .query_map([], |r| {
                Ok(ScanStatus {
                    source: r.get(0)?,
                    error: r.get(1)?,
                    updated_at: time(r.get(2)?),
                })
            })
            .map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)
    }

    pub fn setting(&self, key: &str) -> Result<Option<String>, CoreError> {
        self.conn
            .query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| r.get(0))
            .optional()
            .map_err(err)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<(), CoreError> {
        self.conn
            .execute("INSERT OR REPLACE INTO settings VALUES (?1, ?2)", [key, value])
            .map(drop)
            .map_err(err)
    }

    /// Appends a connect event and drops events older than the newest `HISTORY_KEEP`.
    pub fn record_connect(&self, host_id: &str, method: ConnectMethod) -> Result<(), CoreError> {
        let method = match method {
            ConnectMethod::SsmShell => "ssm",
            ConnectMethod::Ssh => "ssh",
            ConnectMethod::SshOverSsm => "ssh-over-ssm",
        };
        self.conn
            .execute(
                "INSERT INTO history (host_id, method, at) VALUES (?1, ?2, ?3)",
                params![host_id, method, now()],
            )
            .map_err(err)?;
        self.conn
            .execute(
                "DELETE FROM history WHERE rowid <= (SELECT MAX(rowid) FROM history) - ?1",
                [HISTORY_KEEP],
            )
            .map(drop)
            .map_err(err)
    }

    /// Most recently connected host ids, newest first, each once.
    pub fn recent_hosts(&self, limit: usize) -> Result<Vec<HostId>, CoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT host_id FROM history GROUP BY host_id ORDER BY MAX(rowid) DESC LIMIT ?1")
            .map_err(err)?;
        let rows = stmt.query_map([limit as i64], |r| r.get(0)).map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)
    }

    /// Connect events, newest first.
    pub fn history(&self, limit: usize) -> Result<Vec<ConnectEvent>, CoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT host_id, method, at FROM history ORDER BY rowid DESC LIMIT ?1")
            .map_err(err)?;
        let rows = stmt
            .query_map([limit as i64], |r| {
                Ok(ConnectEvent {
                    host_id: r.get(0)?,
                    method: match r.get::<_, Option<String>>(1)?.as_deref() {
                        Some("ssm") => Some(ConnectMethod::SsmShell),
                        Some("ssh") => Some(ConnectMethod::Ssh),
                        Some("ssh-over-ssm") => Some(ConnectMethod::SshOverSsm),
                        _ => None,
                    },
                    at: time(r.get(2)?),
                })
            })
            .map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)
    }
}

/// History rows kept; older connect events are dropped.
const HISTORY_KEEP: i64 = 5000;

/// One connect from history. `method` is `None` for events recorded before v0.3.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectEvent {
    pub host_id: HostId,
    pub method: Option<ConnectMethod>,
    pub at: SystemTime,
}

fn row_to_host(r: &Row) -> rusqlite::Result<Host> {
    let kind: String = r.get("kind")?;
    let source = match kind.as_str() {
        "ec2" => HostSource::Ec2 {
            profile: r.get("profile")?,
            account_id: r.get("account_id")?,
            region: r.get("region")?,
            instance_id: r.get("instance_id")?,
            vpc_id: r.get("vpc_id")?,
            subnet_id: r.get("subnet_id")?,
        },
        "ssh" => HostSource::SshConfig {
            alias: r.get("alias")?,
        },
        _ => HostSource::Manual {
            hostname: r.get("hostname")?,
            user: r.get("user")?,
            port: r.get("port")?,
            identity: r.get::<_, Option<String>>("identity")?.map(PathBuf::from),
        },
    };
    let tags: String = r.get("tags")?;
    let state: String = r.get("state")?;
    let ssm: String = r.get("ssm")?;
    let os: String = r.get("os")?;
    Ok(Host {
        id: r.get("id")?,
        name: r.get("name")?,
        source,
        addresses: Addresses {
            private_ip: r.get("private_ip")?,
            public_ip: r.get("public_ip")?,
            public_dns: r.get("public_dns")?,
        },
        tags: serde_json::from_str(&tags).unwrap_or_default(),
        state: match state.as_str() {
            "Running" => HostState::Running,
            "Stopped" => HostState::Stopped,
            "Pending" => HostState::Pending,
            _ => HostState::Unknown,
        },
        ssm: match ssm.as_str() {
            "Online" => SsmStatus::Online,
            "ConnectionLost" => SsmStatus::ConnectionLost,
            _ => SsmStatus::NotManaged,
        },
        os: match os.as_str() {
            "Linux" => HostOs::Linux,
            "Windows" => HostOs::Windows,
            "MacOs" => HostOs::MacOs,
            _ => HostOs::Unknown,
        },
        last_seen: time(r.get("last_seen")?),
    })
}

/// Creates the data dir (0700) and db file (0600) on unix before SQLite touches them.
/// Windows relies on the per-user `%LOCALAPPDATA%` ACL.
fn prepare_paths(data_dir: &Path) -> std::io::Result<PathBuf> {
    let path = data_dir.join("ferry.db");
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(data_dir)?;
        std::fs::set_permissions(data_dir, std::fs::Permissions::from_mode(0o700))?;
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(&path)?;
        // SQLite gives -wal/-shm the same mode as the db file.
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    }
    #[cfg(not(unix))]
    std::fs::create_dir_all(data_dir)?;
    Ok(path)
}

mod tunnels;
pub use tunnels::TunnelPid;

#[cfg(test)]
mod tests;
