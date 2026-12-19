//! Profile discovery from `~/.aws/config` and `~/.aws/credentials`.
//! Uses the SDK's own parser so names, merging and `AWS_CONFIG_FILE` /
//! `AWS_SHARED_CREDENTIALS_FILE` handling match what `aws-config` will load.

use aws_types::os_shim_internal::{Env, Fs};

use crate::CoreError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileKind {
    /// `sso_session = <name>` pointing at an `[sso-session]` section.
    SsoSession,
    /// Legacy SSO: `sso_start_url` on the profile itself.
    Sso,
    CredentialProcess,
    /// `role_arn` with `source_profile` or `credential_source`.
    AssumeRole,
    Static,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AwsProfile {
    pub name: String,
    pub kind: ProfileKind,
    pub region: Option<String>,
}

/// Profiles sorted by name. Missing files give an empty list; a malformed file is an error.
pub async fn load_profiles() -> Result<Vec<AwsProfile>, CoreError> {
    load_with(&Fs::real(), &Env::real()).await
}

async fn load_with(fs: &Fs, env: &Env) -> Result<Vec<AwsProfile>, CoreError> {
    let set = aws_config::profile::load(fs, env, &Default::default(), None)
        .await
        .map_err(|e| CoreError::AwsConfig(e.to_string()))?;
    let mut out: Vec<AwsProfile> = set
        .profiles()
        .filter_map(|name| set.get_profile(name))
        .map(|p| AwsProfile {
            name: p.name().to_owned(),
            kind: kind(|k| p.get(k)),
            region: p.get("region").map(str::to_owned),
        })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

/// Same precedence as the SDK's profile chain: role assumption wins over the base credentials.
fn kind<'a>(get: impl Fn(&str) -> Option<&'a str>) -> ProfileKind {
    if get("role_arn").is_some() {
        ProfileKind::AssumeRole
    } else if get("sso_session").is_some() {
        ProfileKind::SsoSession
    } else if get("sso_start_url").is_some() {
        ProfileKind::Sso
    } else if get("credential_process").is_some() {
        ProfileKind::CredentialProcess
    } else if get("aws_access_key_id").is_some() {
        ProfileKind::Static
    } else {
        ProfileKind::Unknown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONFIG: &str = "\
[default]
region = us-east-1

[profile legacy-sso]
sso_start_url = https://example.awsapps.com/start
sso_region = us-east-1
sso_account_id = 111111111111
sso_role_name = Dev

[profile new-sso]
sso_session = corp
sso_account_id = 111111111111
sso_role_name = Dev
region = eu-west-1

[sso-session corp]
sso_start_url = https://example.awsapps.com/start
sso_region = us-east-1

[profile proc]
credential_process = /usr/local/bin/creds

[profile role]
role_arn = arn:aws:iam::222222222222:role/Admin
source_profile = default

[profile empty]

[notprefixed]
region = us-west-2
";

    const CREDENTIALS: &str = "\
[default]
aws_access_key_id = AKIDEXAMPLE
aws_secret_access_key = SECRETEXAMPLE

[only-creds]
aws_access_key_id = AKIDEXAMPLE2
aws_secret_access_key = SECRETEXAMPLE2
";

    fn env() -> Env {
        Env::from_slice(&[
            ("AWS_CONFIG_FILE", "/fx/config"),
            ("AWS_SHARED_CREDENTIALS_FILE", "/fx/credentials"),
            ("HOME", "/nohome"),
        ])
    }

    #[tokio::test]
    async fn classifies_every_kind_and_honors_env_paths() {
        let fs = Fs::from_slice(&[("/fx/config", CONFIG), ("/fx/credentials", CREDENTIALS)]);
        let got = load_with(&fs, &env()).await.unwrap();
        let summary: Vec<(&str, ProfileKind, Option<&str>)> = got
            .iter()
            .map(|p| (p.name.as_str(), p.kind, p.region.as_deref()))
            .collect();
        use ProfileKind::*;
        // `[notprefixed]` is not a valid config-file section and is dropped, like the SDK does.
        assert_eq!(
            summary,
            [
                ("default", Static, Some("us-east-1")),
                ("empty", Unknown, None),
                ("legacy-sso", Sso, None),
                ("new-sso", SsoSession, Some("eu-west-1")),
                ("only-creds", Static, None),
                ("proc", CredentialProcess, None),
                ("role", AssumeRole, None),
            ]
        );
    }

    #[tokio::test]
    async fn missing_files_give_empty_list() {
        assert_eq!(load_with(&Fs::from_slice(&[]), &env()).await.unwrap(), []);
    }

    #[tokio::test]
    async fn broken_file_is_an_error_without_secrets() {
        let fs = Fs::from_slice(&[
            ("/fx/config", "region = us-east-1\n[default]\n"),
            ("/fx/credentials", CREDENTIALS),
        ]);
        let err = load_with(&fs, &env()).await.unwrap_err();
        let CoreError::AwsConfig(msg) = err else {
            panic!("{err:?}")
        };
        assert!(!msg.contains("SECRETEXAMPLE"), "{msg}");
    }

    #[tokio::test]
    async fn garbage_line_in_credentials_is_an_error() {
        let fs = Fs::from_slice(&[
            ("/fx/config", CONFIG),
            ("/fx/credentials", "[default]\n  continuation without property\n"),
        ]);
        assert!(load_with(&fs, &env()).await.is_err());
    }
}
