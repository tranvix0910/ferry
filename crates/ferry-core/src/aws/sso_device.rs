//! Native SSO sign-in with the OAuth device flow (docs/PLAN.md §4.4): RegisterClient ->
//! StartDeviceAuthorization -> poll CreateToken. The token goes to `~/.aws/sso/cache/<sha1>.json` in
//! AWS CLI's format so `aws` and the SDKs reuse it. Tokens are never logged; nothing here derives `Debug`.

use std::path::{Path, PathBuf};
use std::time::Duration;

use aws_config::BehaviorVersion;
use aws_sdk_ssooidc::Client;
use aws_sdk_ssooidc::primitives::{DateTime, DateTimeFormat};
use aws_types::os_shim_internal::{Env, Fs};
use aws_types::region::Region;
use sha1::{Digest, Sha1};

use super::credentials::map_sdk_error;
use crate::CoreError;

const DEVICE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";
/// RFC 8628 §3.5: add 5 s to the interval on `slow_down`.
const SLOW_DOWN: Duration = Duration::from_secs(5);

/// Where and how a profile signs in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SsoTarget {
    pub start_url: String,
    pub region: String,
    /// `[sso-session <name>]`; `None` for legacy profiles with `sso_start_url` on the profile.
    pub session: Option<String>,
    pub scopes: Vec<String>,
}

impl SsoTarget {
    /// AWS CLI keys the cache by session name for `[sso-session]`, by start URL for legacy profiles.
    pub fn cache_key(&self) -> &str {
        self.session.as_deref().unwrap_or(&self.start_url)
    }
}

/// What the user types or opens to approve the sign-in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceCode {
    pub user_code: String,
    pub verification_uri: String,
    pub verification_uri_complete: Option<String>,
}

/// `~/.aws/sso/cache/<lowercase hex sha1(key)>.json`, the AWS CLI / SDK cache file name.
pub fn cache_file(dir: &Path, key: &str) -> PathBuf {
    dir.join(format!("{}.json", hex::encode(Sha1::digest(key.as_bytes()))))
}

/// The SSO settings of `profile` from `~/.aws/config` (honours `AWS_CONFIG_FILE`).
pub async fn target(profile: &str) -> Result<SsoTarget, CoreError> {
    target_with(&Fs::real(), &Env::real(), profile).await
}

async fn target_with(fs: &Fs, env: &Env, profile: &str) -> Result<SsoTarget, CoreError> {
    let set = aws_config::profile::load(fs, env, &Default::default(), None)
        .await
        .map_err(|e| CoreError::AwsConfig(e.to_string()))?;
    let not_sso = || CoreError::AwsConfig(format!("profile {profile} is not an SSO profile"));
    let p = set.get_profile(profile).ok_or_else(not_sso)?;
    let (start_url, region, session, scopes) = match p.get("sso_session") {
        Some(name) => {
            let s = set
                .sso_session(name)
                .ok_or_else(|| CoreError::AwsConfig(format!("sso-session {name} not found")))?;
            (
                s.get("sso_start_url"),
                s.get("sso_region"),
                Some(name.to_owned()),
                s.get("sso_registration_scopes").unwrap_or_default(),
            )
        }
        None => (p.get("sso_start_url"), p.get("sso_region"), None, ""),
    };
    let (Some(start_url), Some(region)) = (start_url, region) else {
        return Err(not_sso());
    };
    crate::validate::region(region)?;
    Ok(SsoTarget {
        start_url: start_url.to_owned(),
        region: region.to_owned(),
        session,
        scopes: scopes
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect(),
    })
}

/// Unauthenticated SSO OIDC client for the target's region.
pub async fn client(target: &SsoTarget) -> Client {
    let conf = aws_config::defaults(BehaviorVersion::latest())
        .region(Region::new(target.region.clone()))
        .no_credentials()
        .load()
        .await;
    Client::new(&conf)
}

/// Runs the device flow and writes the cache file. `on_code` shows the code and opens the browser.
/// `profile` only labels errors.
pub async fn login(
    client: &Client,
    profile: &str,
    target: &SsoTarget,
    cache_dir: &Path,
    on_code: impl FnOnce(&DeviceCode),
) -> Result<PathBuf, CoreError> {
    let with_scopes = !target.scopes.is_empty();
    let reg = client
        .register_client()
        .client_name(format!("ferry-{}", now()))
        .client_type("public")
        .set_scopes(with_scopes.then(|| target.scopes.clone()))
        .set_grant_types(with_scopes.then(|| vec![DEVICE_GRANT.into(), "refresh_token".into()]))
        .set_issuer_url(with_scopes.then(|| target.start_url.clone()))
        .send()
        .await
        .map_err(|e| map_sdk_error(profile, e))?;
    let (client_id, client_secret) = (required(reg.client_id())?, required(reg.client_secret())?);
    let auth = client
        .start_device_authorization()
        .client_id(client_id)
        .client_secret(client_secret)
        .start_url(&target.start_url)
        .send()
        .await
        .map_err(|e| map_sdk_error(profile, e))?;
    on_code(&DeviceCode {
        user_code: required(auth.user_code())?.to_owned(),
        verification_uri: required(auth.verification_uri())?.to_owned(),
        verification_uri_complete: auth.verification_uri_complete().map(str::to_owned),
    });
    let device_code = required(auth.device_code())?;
    let mut interval = Duration::from_secs(auth.interval().max(1) as u64);
    // 600 s is the OIDC default lifetime when the response leaves it out.
    let expires_in = if auth.expires_in() > 0 {
        auth.expires_in()
    } else {
        600
    };
    let deadline = tokio::time::Instant::now() + Duration::from_secs(expires_in as u64);
    let token = loop {
        tokio::time::sleep(interval).await;
        let res = client
            .create_token()
            .grant_type(DEVICE_GRANT)
            .device_code(device_code)
            .client_id(client_id)
            .client_secret(client_secret)
            .send()
            .await;
        match res {
            Ok(t) => break t,
            Err(e) => match e.as_service_error() {
                Some(s) if s.is_authorization_pending_exception() => {}
                Some(s) if s.is_slow_down_exception() => interval += SLOW_DOWN,
                _ => return Err(map_sdk_error(profile, e)),
            },
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(CoreError::SsoExpired {
                profile: profile.to_owned(),
            });
        }
    };
    let expires_at = now() + i64::from(token.expires_in());
    let mut body = serde_json::json!({
        "startUrl": target.start_url,
        "region": target.region,
        "accessToken": required(token.access_token())?,
        "expiresAt": iso(expires_at)?,
        "clientId": client_id,
        "clientSecret": client_secret,
        "registrationExpiresAt": iso(reg.client_secret_expires_at())?,
    });
    if let Some(r) = token.refresh_token() {
        body["refreshToken"] = r.into();
    }
    let path = cache_file(cache_dir, target.cache_key());
    write_private(&path, body.to_string().as_bytes())
        .map_err(|e| CoreError::AwsConfig(format!("cannot write {}: {e}", path.display())))?;
    Ok(path)
}

/// [`login`] for a profile from `~/.aws/config`, writing to `cache_dir`. Returns the cache file.
pub async fn sign_in(
    profile: &str,
    cache_dir: &Path,
    on_code: impl FnOnce(&DeviceCode),
) -> Result<PathBuf, CoreError> {
    let target = target(crate::connect::profile_name(profile)?).await?;
    login(&client(&target).await, profile, &target, cache_dir, on_code).await
}

fn required(v: Option<&str>) -> Result<&str, CoreError> {
    v.ok_or_else(|| CoreError::Aws {
        code: "IncompleteResponse".into(),
        message: "SSO OIDC response is missing fields".into(),
    })
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// `2026-01-01T00:00:00Z`, as AWS CLI writes it.
fn iso(secs: i64) -> Result<String, CoreError> {
    DateTime::from_secs(secs)
        .fmt(DateTimeFormat::DateTime)
        .map_err(|e| CoreError::AwsConfig(e.to_string()))
}

/// Writes via a 0600 temp file and rename, so a crash never leaves a half-written file.
pub(crate) fn write_private(path: &Path, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".ferry-tmp");
    let tmp = std::path::PathBuf::from(tmp);
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
    // shortcut: on Windows the file inherits the profile directory ACL (user-only by default).
    let mut f = opts.open(&tmp)?;
    f.write_all(data)?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use aws_sdk_ssooidc::operation::create_token::{CreateTokenError, CreateTokenOutput};
    use aws_sdk_ssooidc::operation::register_client::RegisterClientOutput;
    use aws_sdk_ssooidc::operation::start_device_authorization::StartDeviceAuthorizationOutput;
    use aws_sdk_ssooidc::types::error::{AuthorizationPendingException, SlowDownException};
    use aws_smithy_mocks::{RuleMode, mock, mock_client};

    #[test]
    fn cache_file_matches_aws_cli() {
        // Vectors from botocore / aws-config: lowercase hex SHA-1 of the session name or start URL.
        let dir = Path::new("cache");
        for (key, hash) in [
            ("dev-scopes", "75e4d41276d8bd17f85986fc6cccef29fd725ce3"),
            (
                "https://d-92671207e4.awsapps.com/start",
                "13f9d35043871d073ab260e020f0ffde092cb14b",
            ),
        ] {
            assert_eq!(cache_file(dir, key), dir.join(format!("{hash}.json")));
        }
    }

    #[tokio::test]
    async fn reads_sso_session_and_legacy_profiles() {
        let config = "\
[profile new]
sso_session = corp
sso_account_id = 123456789012
[sso-session corp]
sso_start_url = https://corp.awsapps.com/start
sso_region = eu-west-1
sso_registration_scopes = sso:account:access
[profile old]
sso_start_url = https://old.awsapps.com/start
sso_region = us-east-1
[profile keys]
region = us-east-1
";
        let fs = Fs::from_slice(&[("cfg", config)]);
        let env = Env::from_slice(&[
            ("AWS_CONFIG_FILE", "cfg"),
            ("AWS_SHARED_CREDENTIALS_FILE", "none"),
        ]);
        let new = target_with(&fs, &env, "new").await.unwrap();
        assert_eq!(new.cache_key(), "corp");
        assert_eq!(new.region, "eu-west-1");
        assert_eq!(new.scopes, ["sso:account:access"]);
        let old = target_with(&fs, &env, "old").await.unwrap();
        assert_eq!(old.cache_key(), "https://old.awsapps.com/start");
        assert!(old.scopes.is_empty());
        assert!(target_with(&fs, &env, "keys").await.is_err());
        assert!(target_with(&fs, &env, "missing").await.is_err());
    }

    #[tokio::test(start_paused = true)]
    async fn device_flow_polls_and_writes_cli_cache() {
        let reg = mock!(Client::register_client)
            .match_requests(|r| r.scopes() == ["sso:account:access"])
            .then_output(|| {
                RegisterClientOutput::builder()
                    .client_id("cid")
                    .client_secret("csecret")
                    .client_secret_expires_at(1_767_225_600)
                    .build()
            });
        let auth = mock!(Client::start_device_authorization)
            .match_requests(|r| r.start_url() == Some("https://corp.awsapps.com/start"))
            .then_output(|| {
                StartDeviceAuthorizationOutput::builder()
                    .device_code("dcode")
                    .user_code("ABCD-EFGH")
                    .verification_uri("https://device.sso.eu-west-1.amazonaws.com/")
                    .verification_uri_complete(
                        "https://device.sso.eu-west-1.amazonaws.com/?user_code=ABCD-EFGH",
                    )
                    .interval(5)
                    .expires_in(600)
                    .build()
            });
        let token = mock!(Client::create_token)
            .match_requests(|r| r.device_code() == Some("dcode") && r.grant_type() == Some(DEVICE_GRANT))
            .sequence()
            .error(|| {
                CreateTokenError::AuthorizationPendingException(
                    AuthorizationPendingException::builder().build(),
                )
            })
            .error(|| CreateTokenError::SlowDownException(SlowDownException::builder().build()))
            .output(|| {
                CreateTokenOutput::builder()
                    .access_token("atoken")
                    .refresh_token("rtoken")
                    .expires_in(28_800)
                    .build()
            })
            .build();
        let client = mock_client!(aws_sdk_ssooidc, RuleMode::MatchAny, [&reg, &auth, &token]);
        let target = SsoTarget {
            start_url: "https://corp.awsapps.com/start".into(),
            region: "eu-west-1".into(),
            session: Some("corp".into()),
            scopes: vec!["sso:account:access".into()],
        };
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("sso/cache");
        let started = tokio::time::Instant::now();
        let mut shown = None;
        let path = login(&client, "new", &target, &cache, |c| shown = Some(c.clone()))
            .await
            .unwrap();
        // 5 s, 5 s (pending), then 10 s after slow_down.
        assert_eq!(started.elapsed(), Duration::from_secs(20));
        assert_eq!(token.num_calls(), 3);
        assert_eq!(shown.unwrap().user_code, "ABCD-EFGH");
        assert_eq!(path, cache_file(&cache, "corp"));
        let v: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(v["accessToken"], "atoken");
        assert_eq!(v["refreshToken"], "rtoken");
        assert_eq!(v["clientId"], "cid");
        assert_eq!(v["clientSecret"], "csecret");
        assert_eq!(v["region"], "eu-west-1");
        assert_eq!(v["startUrl"], "https://corp.awsapps.com/start");
        assert_eq!(v["registrationExpiresAt"], "2026-01-01T00:00:00Z");
        let exp = v["expiresAt"].as_str().unwrap();
        assert!(exp.ends_with('Z') && DateTime::from_str(exp, DateTimeFormat::DateTime).is_ok());
        // The expiry warner reads the same file.
        assert_eq!(
            crate::tunnel::sso::cached_tokens(&cache)[0].0,
            "https://corp.awsapps.com/start"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
    }

    #[tokio::test(start_paused = true)]
    async fn denied_sign_in_fails_without_writing() {
        let reg = mock!(Client::register_client).then_output(|| {
            RegisterClientOutput::builder()
                .client_id("c")
                .client_secret("s")
                .build()
        });
        let auth = mock!(Client::start_device_authorization).then_output(|| {
            StartDeviceAuthorizationOutput::builder()
                .device_code("d")
                .user_code("U")
                .verification_uri("https://x/")
                .interval(1)
                .expires_in(60)
                .build()
        });
        let token = mock!(Client::create_token).then_error(|| {
            CreateTokenError::AccessDeniedException(
                aws_sdk_ssooidc::types::error::AccessDeniedException::builder().build(),
            )
        });
        let client = mock_client!(aws_sdk_ssooidc, RuleMode::MatchAny, [&reg, &auth, &token]);
        let target = SsoTarget {
            start_url: "https://old/start".into(),
            region: "us-east-1".into(),
            session: None,
            scopes: vec![],
        };
        let dir = tempfile::tempdir().unwrap();
        assert!(login(&client, "old", &target, dir.path(), |_| {}).await.is_err());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}
