//! `ferry proxy-ssm <instance-id> <port> --profile p --region r`: ssh's ProxyCommand for SSH over SSM.
//! Starts `AWS-StartSSHSession` and runs the plugin on ferry's own stdin/stdout, which ssh owns.

use anyhow::{Context, Result};
use ferry_core::connect::{self, proxy_ssm};
use ferry_core::messages as msg;
use ferry_core::{CoreError, validate};
use ferry_platform::{BinaryKind, Platform};

pub fn run(p: &impl Platform, instance_id: &str, port: u32, profile: &str, region: &str) -> Result<()> {
    let port = validate::port(port)?;
    let host = proxy_ssm::proxy_host(profile, region, instance_id)?;
    let plugin = p
        .find_binary(BinaryKind::SessionManagerPlugin)
        .context(msg::PLUGIN_MISSING)?;
    let doc = proxy_ssm::session_doc(port);
    let rt = tokio::runtime::Runtime::new()?;
    let session = rt
        .block_on(connect::start_session_doc(&host, Some(&doc)))
        .map_err(|e| match &e {
            CoreError::SsoExpired { profile } => anyhow::anyhow!(msg::sso_expired(profile)),
            _ => e.into(),
        })?;
    drop(rt);
    crate::run_interactive(connect::ssm_doc_invocation(&plugin, &host, &session, &doc)?)
}
