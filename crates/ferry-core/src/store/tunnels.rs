//! `tunnel_presets` and `tunnel_pids` (docs/PLAN.md §4.7, §4.8).

use rusqlite::{OptionalExtension, Row, params};

use super::{Store, err};
use crate::CoreError;
use crate::tunnel::{TunnelMethod, TunnelPreset};

/// A tunnel child started by a Ferry process (`owner_pid`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TunnelPid {
    pub preset_id: String,
    pub pid: u32,
    pub name: String,
    pub owner_pid: u32,
}

fn row_to_preset(r: &Row) -> rusqlite::Result<TunnelPreset> {
    let method: String = r.get("method")?;
    Ok(TunnelPreset {
        id: r.get("id")?,
        name: r.get("name")?,
        via_host_id: r.get("via_host_id")?,
        method: if method == "ssm" {
            TunnelMethod::Ssm
        } else {
            TunnelMethod::Ssh
        },
        local_port: r.get("local_port")?,
        remote_host: r.get("remote_host")?,
        remote_port: r.get("remote_port")?,
        auto_reconnect: r.get("auto_reconnect")?,
        start_on_launch: r.get("start_on_launch")?,
    })
}

impl Store {
    pub fn tunnel_presets(&self) -> Result<Vec<TunnelPreset>, CoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT * FROM tunnel_presets ORDER BY name, id")
            .map_err(err)?;
        let rows = stmt.query_map([], row_to_preset).map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)
    }

    pub fn tunnel_preset(&self, id: &str) -> Result<Option<TunnelPreset>, CoreError> {
        self.conn
            .query_row("SELECT * FROM tunnel_presets WHERE id = ?1", [id], row_to_preset)
            .optional()
            .map_err(err)
    }

    /// Inserts or replaces by id. Fails if another preset already uses the local port.
    pub fn save_tunnel_preset(&self, p: &TunnelPreset) -> Result<(), CoreError> {
        self.conn
            .execute(
                // Upsert on id only: OR REPLACE would delete another preset holding the same local port.
                "INSERT INTO tunnel_presets VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)
                 ON CONFLICT(id) DO UPDATE SET name = ?2, via_host_id = ?3, method = ?4, local_port = ?5,
                 remote_host = ?6, remote_port = ?7, auto_reconnect = ?8, start_on_launch = ?9",
                params![
                    p.id,
                    p.name,
                    p.via_host_id,
                    match p.method {
                        TunnelMethod::Ssm => "ssm",
                        TunnelMethod::Ssh => "ssh",
                    },
                    p.local_port,
                    p.remote_host,
                    p.remote_port,
                    p.auto_reconnect,
                    p.start_on_launch,
                ],
            )
            .map(drop)
            .map_err(err)
    }

    /// Deletes the preset and its pid row. Stop the tunnel first.
    pub fn delete_tunnel_preset(&self, id: &str) -> Result<(), CoreError> {
        self.conn
            .execute("DELETE FROM tunnel_presets WHERE id = ?1", [id])
            .map_err(err)?;
        self.clear_tunnel_pid(id)
    }

    pub fn tunnel_pids(&self) -> Result<Vec<TunnelPid>, CoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT preset_id, pid, name, owner_pid FROM tunnel_pids")
            .map_err(err)?;
        let rows = stmt
            .query_map([], |r| {
                Ok(TunnelPid {
                    preset_id: r.get(0)?,
                    pid: r.get(1)?,
                    name: r.get(2)?,
                    owner_pid: r.get(3)?,
                })
            })
            .map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)
    }

    pub fn set_tunnel_pid(&self, row: &TunnelPid) -> Result<(), CoreError> {
        self.conn
            .execute(
                "INSERT OR REPLACE INTO tunnel_pids VALUES (?1, ?2, ?3, ?4)",
                params![row.preset_id, row.pid, row.name, row.owner_pid],
            )
            .map(drop)
            .map_err(err)
    }

    pub fn clear_tunnel_pid(&self, preset_id: &str) -> Result<(), CoreError> {
        self.conn
            .execute("DELETE FROM tunnel_pids WHERE preset_id = ?1", [preset_id])
            .map(drop)
            .map_err(err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preset(id: &str, port: u16) -> TunnelPreset {
        TunnelPreset {
            id: id.into(),
            name: format!("t{port}"),
            via_host_id: "ssh:bastion".into(),
            method: TunnelMethod::Ssh,
            local_port: port,
            remote_host: Some("db.internal".into()),
            remote_port: 5432,
            auto_reconnect: true,
            start_on_launch: false,
        }
    }

    #[test]
    fn presets_and_pids_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(dir.path()).unwrap();
        let a = preset("a", 5433);
        s.save_tunnel_preset(&a).unwrap();
        assert!(
            s.save_tunnel_preset(&preset("b", 5433)).is_err(),
            "local port is unique"
        );
        assert_eq!(
            s.tunnel_presets().unwrap().len(),
            1,
            "the conflict did not delete `a`"
        );
        let mut a2 = a.clone();
        a2.remote_host = None;
        a2.method = TunnelMethod::Ssm;
        s.save_tunnel_preset(&a2).unwrap();
        assert_eq!(s.tunnel_presets().unwrap(), [a2.clone()]);
        assert_eq!(s.tunnel_preset("a").unwrap(), Some(a2));

        let row = TunnelPid {
            preset_id: "a".into(),
            pid: 42,
            name: "ssh".into(),
            owner_pid: 7,
        };
        s.set_tunnel_pid(&row).unwrap();
        assert_eq!(s.tunnel_pids().unwrap(), [row]);
        s.delete_tunnel_preset("a").unwrap();
        assert!(s.tunnel_presets().unwrap().is_empty());
        assert!(
            s.tunnel_pids().unwrap().is_empty(),
            "pid row goes with the preset"
        );
    }
}
