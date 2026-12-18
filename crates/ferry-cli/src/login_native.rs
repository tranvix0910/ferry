//! `ferry login <profile> --native`: SSO device flow without the AWS CLI.

use anyhow::{Context, Result};
use ferry_core::aws::sso_device;
use ferry_core::tunnel::sso;

pub fn run(profile: &str) -> Result<()> {
    let dir = sso::cache_dir().context("home directory not found")?;
    let rt = tokio::runtime::Runtime::new()?;
    rt.block_on(sso_device::sign_in(profile, &dir, |c| {
        let url = c
            .verification_uri_complete
            .as_deref()
            .unwrap_or(&c.verification_uri);
        eprintln!("Approve sign-in in your browser with code {}: {url}", c.user_code);
        if let Err(e) = ferry_platform::open_url(url) {
            eprintln!("Could not open the browser ({e}). Open the link above.");
        }
    }))?;
    eprintln!("Signed in to {profile}.");
    Ok(())
}
