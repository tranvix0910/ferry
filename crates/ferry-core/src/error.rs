/// Error kinds returned to shells. Shells own the user-facing copy (docs/PLAN.md §7).
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum CoreError {
    #[error("invalid {field}: {value:?}")]
    Invalid { field: &'static str, value: String },
    #[error("SSO session expired for profile {profile}")]
    SsoExpired { profile: String },
    #[error("AWS error {code}: {message}")]
    Aws { code: String, message: String },
    #[error("AWS config error: {0}")]
    AwsConfig(String),
    #[error("storage error: {0}")]
    Storage(String),
}
