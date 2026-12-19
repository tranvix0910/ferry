//! One refresh pass shared by the CLI and the FFI: scan SSH config and AWS profiles into the store.

use std::path::{Path, PathBuf};

use crate::CoreError;
use crate::aws::profiles::load_profiles;
use crate::config::ssh::{self, SshConfig};
use crate::inventory::scan::{ProfileScan, ScanSummary, SourceStatus, scan};
use crate::store::Store;

/// `$HOME`, or `%USERPROFILE%` on Windows.
pub fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

/// Rescans `~/.ssh/config` hosts into the cache. `ssh` is the absolute `ssh` binary, if found.
pub fn scan_ssh(store: &mut Store, home: &Path, ssh: Option<&Path>) -> Result<usize, CoreError> {
    let mut cfg = SshConfig::load(&ssh::user_config(home), home);
    let lazy = cfg.resolve_on_demand(store.setting(ssh::RESOLVE_ON_DEMAND_KEY)?.as_deref());
    if let (Some(bin), false) = (ssh, lazy) {
        cfg.resolve_all(bin);
    }
    let hosts = cfg.hosts();
    store.replace_hosts("ssh:", &hosts)?;
    store.set_scan_status("ssh", None)?;
    Ok(hosts.len())
}

/// Profile names to scan: `only` if given (each must exist), else every configured profile.
pub async fn profile_names(only: &[String]) -> Result<Vec<String>, CoreError> {
    let all: Vec<String> = load_profiles().await?.into_iter().map(|p| p.name).collect();
    for name in only {
        if !all.contains(name) {
            return Err(CoreError::Invalid {
                field: "profile",
                value: name.clone(),
            });
        }
    }
    Ok(if only.is_empty() { all } else { only.to_vec() })
}

/// Scans EC2 + SSM for `profiles` over all enabled regions.
pub async fn scan_aws(profiles: &[String]) -> ScanSummary {
    let mut scans = Vec::with_capacity(profiles.len());
    for p in profiles {
        scans.push(ProfileScan::load(p, None).await);
    }
    scan(scans).await
}

/// Store key of a source: `<profile>/<region>`, or `<profile>` when the profile itself failed.
pub fn source_key(s: &SourceStatus) -> String {
    match &s.region {
        Some(r) => format!("{}/{r}", s.profile),
        None => s.profile.clone(),
    }
}

/// Writes a scan into the cache. Each region that listed instances replaces its own cached hosts;
/// a failed profile or region keeps its old hosts (PLAN §4.5).
pub fn save_aws(store: &mut Store, summary: &ScanSummary) -> Result<(), CoreError> {
    for s in &summary.sources {
        if let (Some(account), Some(region)) = (&s.account_id, &s.region) {
            // DescribeInstances failed when the region has an error and no hosts; an SSM-only error still has hosts.
            if s.error.is_none() || s.host_count > 0 {
                let prefix = format!("aws:{account}:{region}:");
                let hosts: Vec<_> = summary
                    .hosts
                    .iter()
                    .filter(|h| h.id.starts_with(&prefix))
                    .cloned()
                    .collect();
                store.replace_hosts(&prefix, &hosts)?;
            }
        }
        let err = s.error.as_ref().map(ToString::to_string);
        store.set_scan_status(&source_key(s), err.as_deref())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inventory::search::fake_hosts;

    fn status(region: Option<&str>, n: usize, error: Option<CoreError>) -> SourceStatus {
        SourceStatus {
            profile: "default".into(),
            region: region.map(Into::into),
            account_id: region.map(|_| "123456789012".into()),
            host_count: n,
            error,
        }
    }

    #[test]
    fn failed_region_keeps_cached_hosts() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(dir.path()).unwrap();
        let hosts = fake_hosts(3); // all aws:123456789012:us-east-1:
        let ok = ScanSummary {
            hosts: hosts.clone(),
            sources: vec![status(Some("us-east-1"), 3, None)],
        };
        save_aws(&mut store, &ok).unwrap();
        assert_eq!(store.load_hosts().unwrap().len(), 3);

        let throttled = CoreError::Aws {
            code: "RequestLimitExceeded".into(),
            message: "slow down".into(),
        };
        let failed = ScanSummary {
            hosts: Vec::new(),
            sources: vec![
                status(Some("us-east-1"), 0, Some(throttled)),
                status(None, 0, None),
            ],
        };
        save_aws(&mut store, &failed).unwrap();
        assert_eq!(
            store.load_hosts().unwrap().len(),
            3,
            "failed region keeps old hosts"
        );
        let st = store.scan_statuses().unwrap();
        assert_eq!(st.len(), 2);
        assert!(
            st.iter()
                .any(|s| s.source == "default/us-east-1" && s.error.is_some())
        );

        let empty = ScanSummary {
            hosts: Vec::new(),
            sources: vec![status(Some("us-east-1"), 0, None)],
        };
        save_aws(&mut store, &empty).unwrap();
        assert!(
            store.load_hosts().unwrap().is_empty(),
            "successful empty scan clears"
        );
    }
}
