//! Native SSO sign-in (#34).

use ferry_core::aws::sso_device;
use ferry_core::connect;
use ferry_core::tunnel::sso;
use ferry_platform::BinaryKind;

use crate::{CoreEvent, FerryCore, FfiError, io_err};

#[uniffi::export(async_runtime = "tokio")]
impl FerryCore {
    /// Signs in with Ferry's own SSO device flow: sends `CoreEvent::DeviceCode`, opens the browser,
    /// and writes the token to the AWS CLI cache. Falls back to `aws sso login` when that fails
    /// and the AWS CLI is installed; the native error is returned if both fail.
    pub async fn sso_login_native(&self, profile: String) -> Result<(), FfiError> {
        connect::profile_name(&profile)?;
        let dir = sso::cache_dir().ok_or_else(|| io_err("home directory not found"))?;
        let native = sso_device::sign_in(&profile, &dir, |c| {
            self.listener.on_event(CoreEvent::DeviceCode {
                profile: profile.clone(),
                user_code: c.user_code.clone(),
                verification_uri: c.verification_uri.clone(),
            });
            let url = c
                .verification_uri_complete
                .clone()
                .unwrap_or_else(|| c.verification_uri.clone());
            // The shell shows the code and link, so a browser that fails to open is not fatal.
            std::thread::spawn(move || ferry_platform::open_url(&url));
        })
        .await;
        match native {
            Ok(_) => Ok(()),
            Err(e) if self.binary(BinaryKind::AwsCli).is_some() => {
                self.sso_login(profile).await.map_err(|_| e.into())
            }
            Err(e) => Err(e.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ConnectMethod, EventListener};
    use ferry_core::inventory::search::fake_hosts;
    use ferry_core::model::HostSource;
    use ferry_core::store::Store;
    use std::sync::Arc;

    struct Nop;
    impl EventListener for Nop {
        fn on_event(&self, _: CoreEvent) {}
    }

    #[tokio::test]
    async fn ssh_over_ssm_needs_ec2_and_valid_profile() {
        let dir = tempfile::tempdir().unwrap();
        let hosts = fake_hosts(1);
        Store::open(dir.path())
            .unwrap()
            .replace_hosts("aws:", &hosts)
            .unwrap();
        let core = FerryCore::open(Arc::new(Nop), dir.path()).unwrap();
        // The test binary has no bundled `ferry` next to it.
        let fake_ssh = dir.path().join(if cfg!(windows) { "ssh.exe" } else { "ssh" });
        std::fs::write(&fake_ssh, "").unwrap();
        core.set_setting("path.ssh".into(), fake_ssh.to_string_lossy().into_owned())
            .unwrap();
        assert_eq!(
            core.connect_command(hosts[0].id.clone(), Some(ConnectMethod::SshOverSsm)),
            Err(FfiError::MissingBinary {
                binary: "ferry".into()
            })
        );
        let mut ssh = hosts[0].clone();
        ssh.source = HostSource::SshConfig { alias: "x".into() };
        assert!(matches!(
            core.ssh_over_ssm_command(&ssh),
            Err(FfiError::Invalid { .. })
        ));
        assert!(matches!(
            core.sso_login_native("-x".into()).await,
            Err(FfiError::Invalid { .. })
        ));
    }
}
