//! Builds SSM shell and SSH invocations (docs/PLAN.md §4.6, §8.2). Nothing here runs a process.

use std::fmt;
use std::path::{Path, PathBuf};

use crate::CoreError;
use crate::model::{Host, HostSource, SsmStatus};
use crate::validate;

pub mod proxy_ssm;
#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectMethod {
    SsmShell,
    Ssh,
    /// `ssh` through `ferry proxy-ssm` (EC2 only); build it with [`proxy_ssm::invocation`].
    SshOverSsm,
}

/// Env var the plugin reads the `StartSession` response from, as AWS CLI does for
/// plugins newer than 1.2.497.0. Keeps `TokenValue` out of argv (narrows PLAN §8.1).
pub const SSM_RESPONSE_ENV: &str = "AWS_SSM_START_SESSION_RESPONSE";

/// A ready-to-run command: absolute program, argv, extra env. Run it without a shell.
/// `Debug` and [`Invocation::redacted`] never show env values, which may hold a session token.
#[derive(Clone, PartialEq, Eq)]
pub struct Invocation {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
}

impl fmt::Debug for Invocation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.redacted())
    }
}

impl Invocation {
    /// Shell-like one-liner for display; env values are replaced with `<redacted>`.
    pub fn redacted(&self) -> String {
        let env = self.env.iter().map(|(k, _)| format!("{k}=<redacted>"));
        let argv = std::iter::once(self.program.to_string_lossy().into_owned())
            .chain(self.args.iter().cloned())
            .map(|a| quote(&a));
        env.chain(argv).collect::<Vec<_>>().join(" ")
    }
}

/// POSIX single-quoting for display only; the command itself never goes through a shell.
fn quote(s: &str) -> String {
    let plain = !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_./:@=%+,".contains(&b));
    if plain {
        s.to_owned()
    } else {
        format!("'{}'", s.replace('\'', r"'\''"))
    }
}

/// The parts of a `StartSession` response the plugin needs. `Debug` hides the token.
#[derive(Clone, PartialEq, Eq)]
pub struct Session {
    pub session_id: String,
    pub stream_url: String,
    pub token_value: String,
}

impl fmt::Debug for Session {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Session")
            .field("session_id", &self.session_id)
            .field("token_value", &"<redacted>")
            .finish_non_exhaustive()
    }
}

impl Session {
    /// Placeholder for `--print` and `connect_command`, so showing a command never opens a session.
    pub fn placeholder() -> Self {
        Self {
            session_id: "<session-id>".into(),
            stream_url: "<stream-url>".into(),
            token_value: "<token>".into(),
        }
    }
}

/// Calls `ssm:StartSession` for an EC2 host. Only call this when about to run the plugin.
pub async fn start_session(host: &Host) -> Result<Session, CoreError> {
    start_session_doc(host, None).await
}

/// `ssm:StartSession` with a document and its parameters (port forwarding, PLAN §4.7).
pub async fn start_session_doc(host: &Host, doc: Option<&SessionDoc>) -> Result<Session, CoreError> {
    let (profile, region, instance_id) = ec2_parts(host)?;
    let config = aws_config::defaults(aws_config::BehaviorVersion::latest())
        .profile_name(profile)
        .region(aws_types::region::Region::new(region.to_owned()))
        .load()
        .await;
    let out = aws_sdk_ssm::Client::new(&config)
        .start_session()
        .target(instance_id)
        .set_document_name(doc.map(|d| d.name.to_owned()))
        .set_parameters(doc.map(|d| {
            d.parameters
                .iter()
                .map(|(k, v)| (k.clone(), vec![v.clone()]))
                .collect()
        }))
        .send()
        .await
        .map_err(|e| crate::aws::credentials::map_sdk_error(profile, e))?;
    let field = |v: Option<&str>| v.map(str::to_owned).ok_or_else(|| aws_missing("StartSession"));
    Ok(Session {
        session_id: field(out.session_id())?,
        stream_url: field(out.stream_url())?,
        token_value: field(out.token_value())?,
    })
}

/// An SSM document plus its parameters, e.g. `AWS-StartPortForwardingSession` with `portNumber`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionDoc {
    pub name: &'static str,
    pub parameters: Vec<(String, String)>,
}

/// The plugin invocation for a `StartSession` made with `doc` (see [`start_session_doc`]).
pub fn ssm_doc_invocation(
    program: &Path,
    host: &Host,
    session: &Session,
    doc: &SessionDoc,
) -> Result<Invocation, CoreError> {
    if !program.is_absolute() {
        return Err(invalid("program", &program.to_string_lossy()));
    }
    validate::host_id(&host.id)?;
    ssm_request(program, host, session, Some(doc))
}

fn aws_missing(op: &str) -> CoreError {
    CoreError::Aws {
        code: "IncompleteResponse".into(),
        message: format!("{op} response is missing fields"),
    }
}

/// Settings key for how Connect reaches an online EC2 host: `SshOverSsm` (default) or `SsmShell`.
pub const EC2_METHOD_SETTING: &str = "connect.ec2";

/// The `connect.ec2` choice; anything but `SsmShell` means SSH over SSM.
pub fn ec2_method(store: &crate::store::Store) -> Result<ConnectMethod, CoreError> {
    Ok(match store.setting(EC2_METHOD_SETTING)?.as_deref() {
        Some("SsmShell") => ConnectMethod::SsmShell,
        _ => ConnectMethod::SshOverSsm,
    })
}

/// PLAN §4.6 default: SSH config/manual hosts use SSH; EC2 uses `ec2` (see [`ec2_method`]) when
/// SSM is online, else SSH only if an SSH config entry matches. `None` means "Not reachable via SSM".
pub fn default_method(host: &Host, hosts: &[Host], ec2: ConnectMethod) -> Option<ConnectMethod> {
    match &host.source {
        HostSource::SshConfig { .. } | HostSource::Manual { .. } => Some(ConnectMethod::Ssh),
        HostSource::Ec2 { .. } if host.ssm == SsmStatus::Online => Some(ec2),
        HostSource::Ec2 { .. } => ssh_alias_for(host, hosts).map(|_| ConnectMethod::Ssh),
    }
}

/// The SSH config alias that points at an EC2 host, matched by alias (name or instance id),
/// IP, or DNS name.
fn ssh_alias_for<'a>(host: &Host, hosts: &'a [Host]) -> Option<&'a str> {
    let HostSource::Ec2 { instance_id, .. } = &host.source else {
        return None;
    };
    let addrs = |h: &Host| {
        [
            &h.addresses.private_ip,
            &h.addresses.public_ip,
            &h.addresses.public_dns,
        ]
        .into_iter()
        .flatten()
        .filter(|a| !a.is_empty())
        .cloned()
        .collect::<Vec<_>>()
    };
    let mine = addrs(host);
    hosts.iter().find_map(|h| match &h.source {
        HostSource::SshConfig { alias }
            if alias == instance_id || alias == &host.name || addrs(h).iter().any(|a| mine.contains(a)) =>
        {
            Some(alias.as_str())
        }
        _ => None,
    })
}

/// Builds the invocation for `method`. `program` is the absolute path of `ssh` or
/// `session-manager-plugin`; `session` is required for [`ConnectMethod::SsmShell`].
pub fn invocation(
    method: ConnectMethod,
    program: &Path,
    host: &Host,
    hosts: &[Host],
    session: Option<&Session>,
) -> Result<Invocation, CoreError> {
    if !program.is_absolute() {
        return Err(invalid("program", &program.to_string_lossy()));
    }
    validate::host_id(&host.id)?;
    match method {
        ConnectMethod::SsmShell => {
            let session = session.ok_or_else(|| invalid("session", "missing"))?;
            ssm(program, host, session)
        }
        ConnectMethod::Ssh => ssh(program, host, hosts),
        // Needs the ferry path and SSH user, which this signature lacks.
        ConnectMethod::SshOverSsm => Err(invalid("method", "SshOverSsm")),
    }
}

fn ssm(program: &Path, host: &Host, s: &Session) -> Result<Invocation, CoreError> {
    ssm_request(program, host, s, None)
}

fn ssm_request(
    program: &Path,
    host: &Host,
    s: &Session,
    doc: Option<&SessionDoc>,
) -> Result<Invocation, CoreError> {
    let (profile, region, instance_id) = ec2_parts(host)?;
    let response = serde_json::json!({
        "SessionId": s.session_id, "TokenValue": s.token_value, "StreamUrl": s.stream_url,
    });
    let mut request = serde_json::json!({ "Target": instance_id });
    if let Some(d) = doc {
        let params: serde_json::Map<_, _> = d
            .parameters
            .iter()
            .map(|(k, v)| (k.clone(), serde_json::json!([v])))
            .collect();
        request["DocumentName"] = d.name.into();
        request["Parameters"] = params.into();
    }
    let suffix = if region.starts_with("cn-") { ".cn" } else { "" };
    Ok(Invocation {
        program: program.to_owned(),
        args: vec![
            SSM_RESPONSE_ENV.into(),
            region.into(),
            "StartSession".into(),
            profile.into(),
            request.to_string(),
            format!("https://ssm.{region}.amazonaws.com{suffix}"),
        ],
        env: vec![(SSM_RESPONSE_ENV.into(), response.to_string())],
    })
}

fn ssh(program: &Path, host: &Host, hosts: &[Host]) -> Result<Invocation, CoreError> {
    let args = match &host.source {
        // Alias comes from the parsed SSH config (it is in `hosts`), so the set check holds.
        HostSource::SshConfig { alias } => vec![validate::ssh_alias(alias)?.to_owned()],
        HostSource::Manual {
            hostname,
            user,
            port,
            identity,
        } => {
            let mut a = vec!["-p".into(), validate::port((*port).into())?.to_string()];
            if let Some(id) = identity {
                let s = id.to_string_lossy();
                if !id.is_absolute() || s.chars().any(char::is_control) {
                    return Err(invalid("identity", &s));
                }
                a.extend(["-i".into(), s.into_owned()]);
            }
            a.push(destination(user.as_deref(), hostname)?);
            a
        }
        HostSource::Ec2 { .. } => match ssh_alias_for(host, hosts) {
            Some(alias) => vec![validate::ssh_alias(alias)?.to_owned()],
            // "Connect with SSH…" on an unmatched instance: plain `ssh <address>`.
            None => {
                let a = &host.addresses;
                let addr = [&a.public_dns, &a.public_ip, &a.private_ip]
                    .into_iter()
                    .flatten()
                    .find(|s| !s.is_empty())
                    .ok_or_else(|| invalid("ssh target", &host.id))?;
                vec![destination(None, addr)?]
            }
        },
    };
    Ok(Invocation {
        program: program.to_owned(),
        args,
        env: Vec::new(),
    })
}

/// `user@host` or `host`; both parts must not look like options or contain separators.
fn destination(user: Option<&str>, hostname: &str) -> Result<String, CoreError> {
    let host = validate::ssh_alias(hostname)
        .ok()
        .filter(|h| !h.contains('@'))
        .ok_or_else(|| invalid("hostname", hostname))?;
    match user {
        None => Ok(host.to_owned()),
        Some(u) => {
            let u = validate::ssh_alias(u)
                .ok()
                .filter(|u| !u.contains('@'))
                .ok_or_else(|| invalid("user", u))?;
            Ok(format!("{u}@{host}"))
        }
    }
}

/// Validated (profile, region, instance id) of an EC2 host.
fn ec2_parts(host: &Host) -> Result<(&str, &str, &str), CoreError> {
    let HostSource::Ec2 {
        profile,
        region,
        instance_id,
        ..
    } = &host.source
    else {
        return Err(invalid("ssm target", &host.id));
    };
    Ok((
        profile_name(profile)?,
        validate::region(region)?,
        validate::instance_id(instance_id)?,
    ))
}

/// AWS profile names reach argv (plugin, `aws sso login`): no option look-alikes, spaces or control chars.
pub fn profile_name(s: &str) -> Result<&str, CoreError> {
    let ok = !s.is_empty() && !s.starts_with('-') && !s.chars().any(|c| c.is_control() || c.is_whitespace());
    if ok { Ok(s) } else { Err(invalid("profile", s)) }
}

fn invalid(field: &'static str, value: &str) -> CoreError {
    CoreError::Invalid {
        field,
        value: value.to_owned(),
    }
}
