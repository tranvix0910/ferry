//! Create and delete AWS profiles in `~/.aws/config` and `~/.aws/credentials`.
//!
//! Edits are line based, so every other section, comment and blank line stays as it was.
//! Before a file changes, its old content is copied to `<file>.bak-ferry-<unix ns>` (mode 0600,
//! since the credentials file holds secrets), then the new content replaces it via temp file and
//! rename. Values are validated before anything is written: none may contain a newline or `[`,
//! which would let a value start a new section.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::CoreError;
use crate::aws::sso_device::write_private;
use crate::connect::profile_name;
use crate::validate;

/// The two shared AWS files, with the same env overrides the SDK and the AWS CLI honour.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AwsFiles {
    pub config: PathBuf,
    pub credentials: PathBuf,
}

impl AwsFiles {
    /// `AWS_CONFIG_FILE` / `AWS_SHARED_CREDENTIALS_FILE`, else `~/.aws/config` and `~/.aws/credentials`.
    pub fn from_env() -> Option<Self> {
        let home = crate::inventory::refresh::home_dir();
        let pick = |var: &str, default: &str| -> Option<PathBuf> {
            match std::env::var_os(var) {
                Some(v) => {
                    let v = PathBuf::from(v);
                    match v.strip_prefix("~") {
                        Ok(rest) => home.as_ref().map(|h| h.join(rest)),
                        Err(_) => Some(v),
                    }
                }
                None => home.as_ref().map(|h| h.join(".aws").join(default)),
            }
        };
        Some(Self {
            config: pick("AWS_CONFIG_FILE", "config")?,
            credentials: pick("AWS_SHARED_CREDENTIALS_FILE", "credentials")?,
        })
    }
}

/// A legacy SSO profile (`sso_start_url` on the profile), which `aws sso login` and Ferry's native
/// sign-in both support.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SsoProfile {
    pub name: String,
    pub start_url: String,
    pub sso_region: String,
    pub account_id: String,
    pub role_name: String,
    pub region: Option<String>,
}

/// An access-key profile: the keys go to the credentials file, the region to the config file.
#[derive(Clone, PartialEq, Eq)]
pub struct KeyProfile {
    pub name: String,
    pub access_key_id: String,
    pub secret_access_key: String,
    /// Required for temporary keys (`ASIA…`).
    pub session_token: Option<String>,
    pub region: Option<String>,
}

impl std::fmt::Debug for KeyProfile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KeyProfile")
            .field("name", &self.name)
            .field("access_key_id", &self.access_key_id)
            .field("secret_access_key", &"(hidden)")
            .field("session_token", &self.session_token.as_ref().map(|_| "(hidden)"))
            .field("region", &self.region)
            .finish()
    }
}

pub fn create_sso(files: &AwsFiles, p: &SsoProfile) -> Result<(), CoreError> {
    let name = new_name(files, &p.name)?;
    let start_url = p.start_url.trim();
    let ok_url = start_url.starts_with("https://") && start_url.len() > "https://".len() && plain(start_url);
    if !ok_url {
        return Err(invalid("SSO start URL", start_url));
    }
    validate::region(p.sso_region.trim()).map_err(|_| invalid("SSO region", &p.sso_region))?;
    let account = p.account_id.trim();
    if !(account.len() == 12 && account.bytes().all(|b| b.is_ascii_digit())) {
        return Err(invalid("account ID", account));
    }
    let role = p.role_name.trim();
    let ok_role = (1..=64).contains(&role.len())
        && role
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "+=,.@_-".contains(c));
    if !ok_role {
        return Err(invalid("role name", role));
    }
    let region = optional_region(&p.region)?;

    let mut body = vec![
        ("sso_start_url", start_url),
        ("sso_region", p.sso_region.trim()),
        ("sso_account_id", account),
        ("sso_role_name", role),
    ];
    if let Some(r) = region {
        body.push(("region", r));
    }
    append_section(&files.config, &config_header(name), &body)
}

pub fn create_key(files: &AwsFiles, p: &KeyProfile) -> Result<(), CoreError> {
    let name = new_name(files, &p.name)?;
    let id = p.access_key_id.trim();
    let ok_id =
        (16..=128).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit());
    if !ok_id {
        return Err(invalid("access key ID", id));
    }
    let secret = p.secret_access_key.trim();
    let ok_secret = (16..=128).contains(&secret.len()) && plain(secret);
    if !ok_secret {
        // Never echo a secret back, not even in an error.
        return Err(invalid("secret access key", "(hidden)"));
    }
    let token = p
        .session_token
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty());
    // AWS sets no maximum token length; this only stops pasted junk.
    let ok_token = token.map_or(!id.starts_with("ASIA"), |t| t.len() <= 16384 && plain(t));
    if !ok_token {
        return Err(invalid(
            "session token",
            if token.is_some() { "(hidden)" } else { "" },
        ));
    }
    let region = optional_region(&p.region)?;

    let mut body = vec![("aws_access_key_id", id), ("aws_secret_access_key", secret)];
    body.extend(token.map(|t| ("aws_session_token", t)));
    append_section(&files.credentials, name, &body)?;
    if let Some(r) = region {
        append_section(&files.config, &config_header(name), &[("region", r)])?;
    }
    Ok(())
}

/// Removes the profile from both files. Returns false when neither file had it.
pub fn delete(files: &AwsFiles, name: &str) -> Result<bool, CoreError> {
    let name = profile_name(name)?;
    let a = remove_sections(&files.config, |s| config_section_is(s, name))?;
    let b = remove_sections(&files.credentials, |s| s == name)?;
    Ok(a || b)
}

fn new_name<'a>(files: &AwsFiles, name: &'a str) -> Result<&'a str, CoreError> {
    let name = profile_name(name.trim())?;
    if name.contains(['[', ']', '#', ';']) {
        return Err(invalid("profile", name));
    }
    let exists = sections(&read(&files.config)?)
        .iter()
        .any(|s| config_section_is(s, name))
        || sections(&read(&files.credentials)?).iter().any(|s| s == name);
    if exists {
        return Err(CoreError::AwsConfig(format!("profile {name} already exists")));
    }
    Ok(name)
}

fn optional_region(r: &Option<String>) -> Result<Option<&str>, CoreError> {
    match r.as_deref().map(str::trim).filter(|r| !r.is_empty()) {
        Some(r) => Ok(Some(validate::region(r)?)),
        None => Ok(None),
    }
}

/// No whitespace, control characters or brackets.
fn plain(s: &str) -> bool {
    !s.chars()
        .any(|c| c.is_whitespace() || c.is_control() || c == '[' || c == ']')
}

fn invalid(field: &'static str, value: &str) -> CoreError {
    CoreError::Invalid {
        field,
        value: value.to_owned(),
    }
}

fn config_header(name: &str) -> String {
    if name == "default" {
        name.to_owned()
    } else {
        format!("profile {name}")
    }
}

/// `[default]` and `[profile default]` both name the default profile in the config file.
fn config_section_is(section: &str, name: &str) -> bool {
    match section.strip_prefix("profile") {
        Some(rest) if rest.starts_with(char::is_whitespace) => rest.trim() == name,
        _ => name == "default" && section == "default",
    }
}

/// The trimmed text inside `[...]` when `line` is a section header.
fn header(line: &str) -> Option<&str> {
    let rest = line.trim_start().strip_prefix('[')?;
    let end = rest.find(']')?;
    Some(rest[..end].trim())
}

fn sections(text: &str) -> Vec<String> {
    text.lines().filter_map(header).map(str::to_owned).collect()
}

fn read(path: &Path) -> Result<String, CoreError> {
    match std::fs::read_to_string(path) {
        Ok(s) => Ok(s),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(io(path, e)),
    }
}

fn io(path: &Path, e: std::io::Error) -> CoreError {
    CoreError::AwsConfig(format!("{}: {e}", path.display()))
}

fn append_section(path: &Path, header: &str, body: &[(&str, &str)]) -> Result<(), CoreError> {
    let old = read(path)?;
    let mut new = old.clone();
    if !new.is_empty() {
        if !new.ends_with('\n') {
            new.push('\n');
        }
        new.push('\n');
    }
    new.push_str(&format!("[{header}]\n"));
    for (k, v) in body {
        new.push_str(&format!("{k} = {v}\n"));
    }
    replace(path, &old, &new)
}

/// Drops each matching section from its header up to the next header. Returns whether any matched.
fn remove_sections(path: &Path, matches: impl Fn(&str) -> bool) -> Result<bool, CoreError> {
    let old = read(path)?;
    let mut new = String::with_capacity(old.len());
    let mut skipping = false;
    let mut found = false;
    for line in old.split_inclusive('\n') {
        if let Some(h) = header(line) {
            skipping = matches(h);
            found |= skipping;
        }
        if !skipping {
            new.push_str(line);
        }
    }
    if found {
        replace(path, &old, new.trim_end_matches('\n').to_owned().as_str())?;
    }
    Ok(found)
}

fn replace(path: &Path, old: &str, new: &str) -> Result<(), CoreError> {
    let mut new = new.to_owned();
    if !new.is_empty() && !new.ends_with('\n') {
        new.push('\n');
    }
    if !old.is_empty() {
        let ns = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let mut bak = path.as_os_str().to_owned();
        bak.push(format!(".bak-ferry-{ns}"));
        write_private(Path::new(&bak), old.as_bytes()).map_err(|e| io(path, e))?;
    }
    write_private(path, new.as_bytes()).map_err(|e| io(path, e))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files() -> (tempfile::TempDir, AwsFiles) {
        let dir = tempfile::tempdir().unwrap();
        let f = AwsFiles {
            config: dir.path().join("config"),
            credentials: dir.path().join("credentials"),
        };
        (dir, f)
    }

    fn sso(name: &str) -> SsoProfile {
        SsoProfile {
            name: name.into(),
            start_url: "https://example.awsapps.com/start".into(),
            sso_region: "us-east-1".into(),
            account_id: "111111111111".into(),
            role_name: "Dev".into(),
            region: Some("eu-west-1".into()),
        }
    }

    fn key(name: &str) -> KeyProfile {
        KeyProfile {
            name: name.into(),
            access_key_id: "AKIAIOSFODNN7EXAMPLE".into(),
            secret_access_key: "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY".into(),
            session_token: None,
            region: Some("ap-southeast-1".into()),
        }
    }

    fn backups(dir: &Path) -> usize {
        std::fs::read_dir(dir)
            .unwrap()
            .filter(|e| {
                e.as_ref()
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .contains(".bak-ferry-")
            })
            .count()
    }

    const EXISTING: &str =
        "# my settings\n[default]\nregion = us-east-1\n\n[profile keep]\nregion = us-west-2 # comment\n";

    #[test]
    fn create_sso_appends_and_keeps_existing_text() {
        let (dir, f) = files();
        std::fs::write(&f.config, EXISTING).unwrap();
        create_sso(&f, &sso("work")).unwrap();
        let text = std::fs::read_to_string(&f.config).unwrap();
        assert!(text.starts_with(EXISTING), "{text}");
        assert!(text.ends_with(
            "\n[profile work]\nsso_start_url = https://example.awsapps.com/start\nsso_region = us-east-1\n\
             sso_account_id = 111111111111\nsso_role_name = Dev\nregion = eu-west-1\n"
        ));
        assert_eq!(backups(dir.path()), 1);
    }

    #[test]
    fn create_key_writes_both_files_private() {
        let (_dir, f) = files();
        create_key(&f, &key("ci")).unwrap();
        assert_eq!(
            std::fs::read_to_string(&f.credentials).unwrap(),
            "[ci]\naws_access_key_id = AKIAIOSFODNN7EXAMPLE\naws_secret_access_key = wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY\n"
        );
        assert_eq!(
            std::fs::read_to_string(&f.config).unwrap(),
            "[profile ci]\nregion = ap-southeast-1\n"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&f.credentials).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    #[test]
    fn default_profile_uses_plain_header() {
        let (_dir, f) = files();
        create_sso(&f, &sso("default")).unwrap();
        assert!(
            std::fs::read_to_string(&f.config)
                .unwrap()
                .starts_with("[default]\n")
        );
    }

    #[test]
    fn duplicate_names_are_refused_in_either_file() {
        let (_dir, f) = files();
        std::fs::write(&f.config, EXISTING).unwrap();
        std::fs::write(&f.credentials, "[only-creds]\naws_access_key_id = X\n").unwrap();
        for name in ["keep", "default", "only-creds"] {
            let err = create_sso(&f, &sso(name)).unwrap_err();
            assert_eq!(
                err,
                CoreError::AwsConfig(format!("profile {name} already exists"))
            );
        }
        assert_eq!(std::fs::read_to_string(&f.config).unwrap(), EXISTING);
    }

    #[test]
    fn values_that_could_inject_sections_are_refused() {
        let (_dir, f) = files();
        let mut p = sso("x");
        p.start_url = "https://a\n[profile evil]".into();
        assert!(create_sso(&f, &p).is_err());
        let mut p = sso("x");
        p.role_name = "Dev]".into();
        assert!(create_sso(&f, &p).is_err());
        assert!(create_sso(&f, &sso("a[b")).is_err());
        assert!(create_sso(&f, &sso("has space")).is_err());
        let mut k = key("x");
        k.secret_access_key = "abcdefghijklmnop\n[evil]".into();
        assert_eq!(
            create_key(&f, &k).unwrap_err(),
            CoreError::Invalid {
                field: "secret access key",
                value: "(hidden)".into()
            }
        );
        assert!(!f.config.exists() && !f.credentials.exists());
    }

    #[test]
    fn delete_removes_only_that_profile_from_both_files() {
        let (dir, f) = files();
        std::fs::write(&f.config, EXISTING).unwrap();
        create_key(&f, &key("ci")).unwrap();
        create_sso(&f, &sso("work")).unwrap();
        assert!(delete(&f, "ci").unwrap());
        let config = std::fs::read_to_string(&f.config).unwrap();
        assert!(config.starts_with(EXISTING));
        assert!(!config.contains("[profile ci]"));
        assert!(config.contains("[profile work]"));
        assert_eq!(std::fs::read_to_string(&f.credentials).unwrap(), "");
        assert!(!delete(&f, "ci").unwrap());
        assert!(backups(dir.path()) >= 3);
    }

    #[test]
    fn delete_default_matches_both_header_forms() {
        let (_dir, f) = files();
        std::fs::write(
            &f.config,
            "[default]\nregion = a\n[profile default]\nregion = b\n[profile x]\n",
        )
        .unwrap();
        assert!(delete(&f, "default").unwrap());
        assert_eq!(std::fs::read_to_string(&f.config).unwrap(), "[profile x]\n");
    }

    #[test]
    fn temporary_keys_need_and_keep_their_session_token() {
        let (_dir, f) = files();
        let mut k = key("temp");
        k.access_key_id = "ASIAIOSFODNN7EXAMPLE".into();
        let refused = |value: &str| CoreError::Invalid {
            field: "session token",
            value: value.into(),
        };
        assert_eq!(create_key(&f, &k).unwrap_err(), refused(""));
        k.session_token = Some("abc\n[evil]".into());
        assert_eq!(create_key(&f, &k).unwrap_err(), refused("(hidden)"));
        assert!(!f.credentials.exists());
        k.session_token = Some(" IQoJb3JpZ2lu//EXAMPLETOKEN== \n".into());
        create_key(&f, &k).unwrap();
        assert!(
            std::fs::read_to_string(&f.credentials)
                .unwrap()
                .ends_with("\naws_session_token = IQoJb3JpZ2lu//EXAMPLETOKEN==\n")
        );
        assert!(!format!("{k:?}").contains("EXAMPLETOKEN"));
    }

    #[test]
    fn key_profile_debug_hides_secret() {
        assert!(!format!("{:?}", key("x")).contains("EXAMPLEKEY"));
    }
}
