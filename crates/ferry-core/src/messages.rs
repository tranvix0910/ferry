//! English CLI output strings (docs/PLAN.md §7). Shells own their own copy.

pub const NO_HOSTS: &str = "No hosts cached. Run `ferry list --refresh` to scan.";
pub const NO_MATCH: &str = "No hosts match.";
pub const NOT_REACHABLE_VIA_SSM: &str = "Not reachable via SSM. Use `--method ssh` to connect with SSH.";
pub const SSM_NOT_EC2: &str = "SSM connects only to EC2 hosts.";
pub const PLUGIN_MISSING: &str = "session-manager-plugin not found. Install it: https://docs.aws.amazon.com/systems-manager/latest/userguide/session-manager-working-with-install-plugin.html";
pub const SSH_MISSING: &str = "ssh not found. Install the OpenSSH client.";
pub const AWS_CLI_MISSING: &str = "AWS CLI not found. Install it to sign in with SSO.";

pub fn unknown_host(id: &str) -> String {
    format!("Unknown host {id:?}. Run `ferry list` to see host ids.")
}

pub fn scan_failed(source: &str, error: &str) -> String {
    format!("Scan failed for {source}: {error}")
}

pub fn scanned(hosts: usize) -> String {
    format!("Scanned {hosts} hosts.")
}

pub fn sso_expired(profile: &str) -> String {
    format!("SSO session for {profile} expired. Run `ferry login {profile}`.")
}

pub fn exited(code: Option<i32>) -> String {
    match code {
        Some(c) => format!("Exited with code {c}."),
        None => "Terminated by a signal.".into(),
    }
}
