//! Settings-driven helpers: binary path overrides, region list and caller identity for Settings.

use std::path::PathBuf;

use ferry_core::CoreError;
use ferry_core::aws::credentials;
use ferry_core::connect;
use ferry_platform::{BinaryKind, Platform};

use crate::{FerryCore, FfiError, lock};

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AccountInfo {
    pub account_id: String,
    pub arn: String,
}

impl FerryCore {
    /// `path.<tool>` if it is an absolute existing file, else the detected binary.
    /// A bad override is reported as `CoreEvent::Error` with source `path.<tool>` and ignored.
    pub(crate) fn binary(&self, kind: BinaryKind) -> Option<PathBuf> {
        let key = kind.setting_key();
        let wanted = lock(&self.store).setting(key).ok().flatten();
        if let Some(p) = wanted.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
            match ferry_platform::binary_override(p) {
                Ok(path) => return Some(path),
                Err(_) => self.report(
                    key,
                    &CoreError::Invalid {
                        field: "path",
                        value: p.to_owned(),
                    },
                ),
            }
        }
        self.platform.find_binary(kind)
    }
}

#[uniffi::export(async_runtime = "tokio")]
impl FerryCore {
    /// Regions enabled for the profile's account (`ec2:DescribeRegions`), for the Settings region picker.
    pub async fn describe_regions(&self, profile: String) -> Result<Vec<String>, FfiError> {
        connect::profile_name(&profile)?;
        Ok(credentials::profile_regions(&profile).await?)
    }

    /// `sts:GetCallerIdentity` for the profile.
    pub async fn caller_identity(&self, profile: String) -> Result<AccountInfo, FfiError> {
        connect::profile_name(&profile)?;
        let (account_id, arn) = credentials::profile_identity(&profile).await?;
        Ok(AccountInfo { account_id, arn })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CoreEvent, EventListener};
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    struct Recorder(Mutex<Vec<CoreEvent>>);
    impl EventListener for Recorder {
        fn on_event(&self, event: CoreEvent) {
            lock(&self.0).push(event);
        }
    }

    #[test]
    fn binary_override_valid_invalid_and_unset() {
        let dir = tempfile::tempdir().unwrap();
        let rec = Arc::new(Recorder::default());
        let core = FerryCore::open(rec.clone(), dir.path()).unwrap();
        let fake = dir.path().join(if cfg!(windows) { "ssh.exe" } else { "ssh" });
        std::fs::write(&fake, "").unwrap();

        core.set_setting("path.ssh".into(), fake.to_string_lossy().into_owned())
            .unwrap();
        assert_eq!(core.binary(BinaryKind::Ssh), Some(fake.clone()));
        assert!(lock(&rec.0).is_empty());

        core.set_setting("path.ssh".into(), "ssh".into()).unwrap();
        assert_eq!(
            core.binary(BinaryKind::Ssh),
            core.platform.find_binary(BinaryKind::Ssh)
        );
        let missing = dir.path().join("nope").to_string_lossy().into_owned();
        core.set_setting("path.aws".into(), missing).unwrap();
        core.binary(BinaryKind::AwsCli);
        let events = lock(&rec.0).clone();
        assert_eq!(events.len(), 2);
        assert!(
            matches!(&events[0], CoreEvent::Error { source, error } if source == "path.ssh" && error.code == "Invalid")
        );
        assert!(matches!(&events[1], CoreEvent::Error { source, .. } if source == "path.aws"));

        core.set_setting("path.ssh".into(), String::new()).unwrap();
        core.binary(BinaryKind::Ssh);
        assert_eq!(lock(&rec.0).len(), 2, "empty override means detected, no error");
    }

    #[tokio::test]
    async fn aws_calls_reject_bad_profile_names() {
        let dir = tempfile::tempdir().unwrap();
        let core = FerryCore::open(Arc::new(Recorder::default()), dir.path()).unwrap();
        assert!(matches!(
            core.describe_regions("-x".into()).await,
            Err(FfiError::Invalid { .. })
        ));
        assert!(matches!(
            core.caller_identity("a b".into()).await,
            Err(FfiError::Invalid { .. })
        ));
    }
}
