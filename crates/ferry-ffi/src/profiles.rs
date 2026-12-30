//! AWS profile create/delete and the in-app terminal's commands.

use ferry_core::aws::profile_edit::{self, AwsFiles, KeyProfile, SsoProfile};
use ferry_core::connect::{self, ConnectMethod};
use ferry_core::validate;

use crate::{FerryCore, FfiError, ferry_cli, io_err, lock};

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SsoProfileInput {
    pub name: String,
    pub start_url: String,
    pub sso_region: String,
    pub account_id: String,
    pub role_name: String,
    pub region: Option<String>,
}

#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct KeyProfileInput {
    pub name: String,
    pub access_key_id: String,
    pub secret_access_key: String,
    /// Required for temporary keys (`ASIA…`).
    pub session_token: Option<String>,
    pub region: Option<String>,
}

/// The shell running in an in-app terminal tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ShellFlavor {
    /// zsh, bash, fish, sh.
    Posix,
    PowerShell,
    Cmd,
}

fn files() -> Result<AwsFiles, FfiError> {
    AwsFiles::from_env().ok_or_else(|| io_err("home directory not found"))
}

/// The line that sets (or with `None` clears) `AWS_PROFILE` in a running shell. Setting it also
/// clears exported access keys, which the AWS CLI and SDKs prefer over `AWS_PROFILE`. Profile names are
/// validated (no whitespace, quotes are not allowed through `profile_name`'s rules either way), so
/// the line is safe to type into the shell.
pub fn profile_switch_line(profile: Option<&str>, shell: ShellFlavor) -> Result<String, FfiError> {
    let Some(p) = profile else {
        return Ok(match shell {
            ShellFlavor::Posix => "unset AWS_PROFILE".into(),
            ShellFlavor::PowerShell => "Remove-Item Env:AWS_PROFILE -ErrorAction SilentlyContinue".into(),
            ShellFlavor::Cmd => "set AWS_PROFILE=".into(),
        });
    };
    let p = connect::profile_name(p)?;
    if p.contains([
        '\'', '"', '`', '$', '%', '&', '|', ';', '<', '>', '(', ')', '\\', '^',
    ]) {
        return Err(FfiError::Invalid {
            field: "profile".into(),
            value: p.into(),
        });
    }
    Ok(match shell {
        ShellFlavor::Posix => format!(
            "unset AWS_ACCESS_KEY_ID AWS_SECRET_ACCESS_KEY AWS_SESSION_TOKEN; export AWS_PROFILE='{p}'"
        ),
        ShellFlavor::PowerShell => format!(
            "Remove-Item Env:AWS_ACCESS_KEY_ID, Env:AWS_SECRET_ACCESS_KEY, Env:AWS_SESSION_TOKEN -ErrorAction SilentlyContinue; $env:AWS_PROFILE = '{p}'"
        ),
        ShellFlavor::Cmd => format!(
            "set AWS_ACCESS_KEY_ID=&set AWS_SECRET_ACCESS_KEY=&set AWS_SESSION_TOKEN=&set AWS_PROFILE={p}"
        ),
    })
}

#[uniffi::export]
impl FerryCore {
    /// Adds an SSO profile to `~/.aws/config`. The old file is backed up first.
    pub fn create_sso_profile(&self, input: SsoProfileInput) -> Result<(), FfiError> {
        let p = SsoProfile {
            name: input.name,
            start_url: input.start_url,
            sso_region: input.sso_region,
            account_id: input.account_id,
            role_name: input.role_name,
            region: input.region,
        };
        Ok(profile_edit::create_sso(&files()?, &p)?)
    }

    /// Adds an access-key profile: keys to `~/.aws/credentials`, region to `~/.aws/config`.
    pub fn create_key_profile(&self, input: KeyProfileInput) -> Result<(), FfiError> {
        let p = KeyProfile {
            name: input.name,
            access_key_id: input.access_key_id,
            secret_access_key: input.secret_access_key,
            session_token: input.session_token,
            region: input.region,
        };
        Ok(profile_edit::create_key(&files()?, &p)?)
    }

    /// Removes the profile from both AWS files (backed up first). False when it was in neither.
    // shortcut: cached hosts found through this profile stay until the next full refresh; drop them
    // here if that confuses people.
    pub fn delete_profile(&self, name: String) -> Result<bool, FfiError> {
        Ok(profile_edit::delete(&files()?, &name)?)
    }

    /// The line to type into an in-app terminal to switch `AWS_PROFILE` (`None` clears it).
    pub fn profile_switch_command(
        &self,
        profile: Option<String>,
        shell: ShellFlavor,
    ) -> Result<String, FfiError> {
        profile_switch_line(profile.as_deref(), shell)
    }

    /// Argv for an in-app terminal tab: `<ferry> connect <id> --method <m>`, or for SSH over SSM the
    /// ssh command itself. A `tab` id, unique per tab, makes that ssh a connection master (see
    /// `mux_argv`). Records the connect in history like `connect` does; the CLI handles the
    /// session token itself.
    pub fn connect_argv(
        &self,
        id: String,
        method: Option<ConnectMethod>,
        tab: Option<String>,
    ) -> Result<Vec<String>, FfiError> {
        validate::host_id(&id)?;
        let ec2 = self.ec2_method();
        let (method, host) = {
            let inv = lock(&self.inventory);
            let host = inv.host(&id)?;
            (inv.method(host, method, ec2)?, host.clone())
        };
        if method == ConnectMethod::SshOverSsm {
            let argv = self.ssh_over_ssm_argv(&host, tab.as_deref())?;
            if lock(&self.store).record_connect(&id, method).is_ok() {
                let _ = self.reload();
            }
            return Ok(argv);
        }
        let ferry = ferry_cli().ok_or_else(|| FfiError::MissingBinary {
            binary: "ferry".into(),
        })?;
        let argv = vec![
            ferry.to_string_lossy().into_owned(),
            "connect".into(),
            id.clone(),
            "--method".into(),
            crate::method_flag(method).into(),
        ];
        if lock(&self.store).record_connect(&id, method).is_ok() {
            let _ = self.reload();
        }
        Ok(argv)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switch_lines_per_shell() {
        let p = Some("prod-admin");
        assert_eq!(
            profile_switch_line(p, ShellFlavor::Posix).unwrap(),
            "unset AWS_ACCESS_KEY_ID AWS_SECRET_ACCESS_KEY AWS_SESSION_TOKEN; export AWS_PROFILE='prod-admin'"
        );
        assert_eq!(
            profile_switch_line(p, ShellFlavor::PowerShell).unwrap(),
            "Remove-Item Env:AWS_ACCESS_KEY_ID, Env:AWS_SECRET_ACCESS_KEY, Env:AWS_SESSION_TOKEN -ErrorAction SilentlyContinue; $env:AWS_PROFILE = 'prod-admin'"
        );
        assert_eq!(
            profile_switch_line(p, ShellFlavor::Cmd).unwrap(),
            "set AWS_ACCESS_KEY_ID=&set AWS_SECRET_ACCESS_KEY=&set AWS_SESSION_TOKEN=&set AWS_PROFILE=prod-admin"
        );
        assert_eq!(
            profile_switch_line(None, ShellFlavor::Posix).unwrap(),
            "unset AWS_PROFILE"
        );
    }

    #[test]
    fn switch_refuses_shell_metacharacters() {
        for bad in ["a'b", "a;rm", "$(x)", "a b", "a\nb", "-x", "a&b", "a%b%"] {
            assert!(
                profile_switch_line(Some(bad), ShellFlavor::Posix).is_err(),
                "{bad}"
            );
        }
    }
}
