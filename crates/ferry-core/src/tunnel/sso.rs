//! `SsoExpiring` warnings from the AWS CLI SSO cache (docs/PLAN.md §4.4).
//! Reads only `startUrl` and `expiresAt`; the token itself is never kept or logged.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use aws_sdk_ssm::primitives::{DateTime, DateTimeFormat};
use aws_types::os_shim_internal::{Env, Fs};

/// Overrides `~/.aws/sso/cache` (tests).
pub const CACHE_DIR_ENV: &str = "FERRY_SSO_CACHE_DIR";

/// Warn this many minutes before `expiresAt`.
pub const WARN_MINUTES: i64 = 15;

pub fn cache_dir() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os(CACHE_DIR_ENV) {
        return Some(d.into());
    }
    crate::inventory::refresh::home_dir().map(|h| h.join(".aws/sso/cache"))
}

/// (start URL, expiry unix seconds) of every cached SSO token in `dir`.
pub fn cached_tokens(dir: &Path) -> Vec<(String, i64)> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .filter_map(|e| {
            let v: serde_json::Value = serde_json::from_slice(&std::fs::read(e.path()).ok()?).ok()?;
            let url = v.get("startUrl")?.as_str()?.to_owned();
            // Older CLIs write `...UTC` instead of `...Z`.
            let at = v.get("expiresAt")?.as_str()?.replace("UTC", "Z");
            Some((
                url,
                DateTime::from_str(&at, DateTimeFormat::DateTime).ok()?.secs(),
            ))
        })
        .collect()
}

/// (profile, SSO start URL) for every SSO profile, legacy or `[sso-session]`.
pub async fn sso_profiles() -> Vec<(String, String)> {
    let Ok(set) = aws_config::profile::load(&Fs::real(), &Env::real(), &Default::default(), None).await
    else {
        return Vec::new();
    };
    set.profiles()
        .filter_map(|name| {
            let p = set.get_profile(name)?;
            let url = p
                .get("sso_start_url")
                .or_else(|| set.sso_session(p.get("sso_session")?)?.get("sso_start_url"))?;
            Some((name.to_owned(), url.to_owned()))
        })
        .collect()
}

/// Profiles whose token expires within [`WARN_MINUTES`] and has not been reported yet.
/// `reported` remembers (profile, expiry), so a refreshed token warns again later.
pub fn due(
    tokens: &[(String, i64)],
    profiles: &[(String, String)],
    now: i64,
    reported: &mut HashSet<(String, i64)>,
) -> Vec<(String, u32)> {
    let mut out = Vec::new();
    for (profile, url) in profiles {
        // Newest token for the start URL wins.
        let Some(exp) = tokens.iter().filter(|(u, _)| u == url).map(|(_, e)| *e).max() else {
            continue;
        };
        let left = exp - now;
        if left > 0 && left <= WARN_MINUTES * 60 && reported.insert((profile.clone(), exp)) {
            out.push((profile.clone(), (left as u64).div_ceil(60) as u32));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_cache_and_warns_once() {
        let dir = tempfile::tempdir().unwrap();
        let w = |name: &str, body: &str| std::fs::write(dir.path().join(name), body).unwrap();
        w(
            "a.json",
            r#"{"startUrl":"https://a/start","expiresAt":"2026-01-01T00:10:00Z","accessToken":"x"}"#,
        );
        w(
            "b.json",
            r#"{"startUrl":"https://b/start","expiresAt":"2026-01-01T02:00:00UTC"}"#,
        );
        w("c.json", "not json");
        w("d.txt", "{}");
        let mut tokens = cached_tokens(dir.path());
        tokens.sort();
        let t0 = 1_767_225_600; // 2026-01-01T00:00:00Z
        assert_eq!(
            tokens,
            [
                ("https://a/start".into(), t0 + 600),
                ("https://b/start".into(), t0 + 7200)
            ]
        );
        let profiles = [
            ("dev".to_owned(), "https://a/start".to_owned()),
            ("prod".to_owned(), "https://b/start".to_owned()),
            ("none".to_owned(), "https://c/start".to_owned()),
        ];
        let mut seen = HashSet::new();
        assert_eq!(due(&tokens, &profiles, t0, &mut seen), [("dev".into(), 10)]);
        assert!(
            due(&tokens, &profiles, t0 + 60, &mut seen).is_empty(),
            "once per token"
        );
        assert!(
            due(&tokens, &profiles, t0 + 700, &mut seen).is_empty(),
            "already expired"
        );
        assert_eq!(
            due(&tokens, &profiles, t0 + 7200 - 899, &mut seen),
            [("prod".into(), 15)]
        );
    }
}
