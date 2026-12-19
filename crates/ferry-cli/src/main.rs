#![forbid(unsafe_code)]

use std::path::PathBuf;
use std::process::Command;

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand, ValueEnum};
use ferry_core::connect::{self, ConnectMethod, Invocation, Session};
use ferry_core::inventory::refresh;
use ferry_core::inventory::search::SearchIndex;
use ferry_core::messages as msg;
use ferry_core::model::{Host, HostSource};
use ferry_core::store::Store;
use ferry_core::{CoreError, validate};
use ferry_platform::{BinaryKind, Platform};

mod login_native;
mod proxy_ssm;

#[derive(Parser)]
#[command(
    name = "ferry",
    version,
    about = "Find EC2 and SSH hosts and connect in one step"
)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// List cached hosts, optionally filtered by a fuzzy query.
    List {
        query: Option<String>,
        #[arg(long)]
        json: bool,
        /// Scan all sources before listing.
        #[arg(long)]
        refresh: bool,
        /// With --refresh, scan only these AWS profiles (repeatable). Default: all.
        #[arg(long = "profile", requires = "refresh")]
        profiles: Vec<String>,
    },
    /// Connect to a host by id (what terminals run).
    Connect {
        host_id: String,
        #[arg(long, value_enum)]
        method: Option<Method>,
        /// Print the command (token redacted) instead of running it.
        #[arg(long)]
        print: bool,
    },
    /// Sign in to an SSO profile with `aws sso login`, or natively with --native.
    Login {
        profile: String,
        /// Use Ferry's own SSO device flow instead of the AWS CLI.
        #[arg(long)]
        native: bool,
    },
    /// ssh ProxyCommand for SSH over SSM: `ssh -o ProxyCommand="ferry proxy-ssm %h %p --profile p --region r" user@i-...`.
    #[command(name = "proxy-ssm")]
    ProxySsm {
        instance_id: String,
        port: u32,
        #[arg(long)]
        profile: String,
        #[arg(long)]
        region: String,
    },
    /// Show what Ferry detects on this machine.
    Doctor,
}

#[derive(Clone, Copy, ValueEnum)]
enum Method {
    Ssm,
    Ssh,
    SshOverSsm,
}

fn main() -> Result<()> {
    let p = ferry_platform::Current;
    match Cli::parse().cmd {
        Cmd::List {
            query,
            json,
            refresh,
            profiles,
        } => list(
            &p,
            query.as_deref().unwrap_or(""),
            json,
            refresh.then_some(&profiles[..]),
        ),
        Cmd::Connect {
            host_id,
            method,
            print,
        } => connect(&p, &host_id, method, print),
        Cmd::Login {
            profile,
            native: true,
        } => login_native::run(&profile),
        Cmd::Login { profile, .. } => login(&p, &profile),
        Cmd::ProxySsm {
            instance_id,
            port,
            profile,
            region,
        } => proxy_ssm::run(&p, &instance_id, port, &profile, &region),
        Cmd::Doctor => {
            doctor(&p);
            Ok(())
        }
    }
}

fn store(p: &impl Platform) -> Result<Store> {
    Ok(Store::open(&p.data_dir())?)
}

/// `refresh`: scan first, limited to these AWS profiles if non-empty.
fn list(p: &impl Platform, query: &str, json: bool, refresh: Option<&[String]>) -> Result<()> {
    let mut store = store(p)?;
    if let Some(profiles) = refresh {
        scan(p, &mut store, profiles)?;
    }
    let hosts = store.load_hosts()?;
    if hosts.is_empty() {
        eprintln!("{}", msg::NO_HOSTS);
        return Ok(());
    }
    let recent = store.recent_hosts(20)?;
    let hits = SearchIndex::new(&hosts, &recent).search(query, hosts.len());
    let hits: Vec<&Host> = hits.into_iter().map(|i| &hosts[i]).collect();
    if json {
        let rows: Vec<_> = hits.iter().map(|h| host_json(h)).collect();
        println!("{}", serde_json::to_string_pretty(&rows)?);
    } else if hits.is_empty() {
        eprintln!("{}", msg::NO_MATCH);
    } else {
        let w = hits.iter().map(|h| h.id.len()).max().unwrap_or(0);
        for h in hits {
            println!("{:<w$}  {:<24}  {:?}/{:?}", h.id, h.name, h.state, h.ssm);
        }
    }
    Ok(())
}

fn host_json(h: &Host) -> serde_json::Value {
    let a = &h.addresses;
    serde_json::json!({
        "id": h.id,
        "name": h.name,
        "state": format!("{:?}", h.state),
        "ssm": format!("{:?}", h.ssm),
        "os": format!("{:?}", h.os),
        "private_ip": a.private_ip,
        "public_ip": a.public_ip,
        "public_dns": a.public_dns,
        "tags": h.tags,
    })
}

/// Rescans SSH config hosts and every AWS profile into the cache. Failing sources are reported, not fatal.
fn scan(p: &impl Platform, store: &mut Store, only: &[String]) -> Result<()> {
    let home = refresh::home_dir().context("home directory not found")?;
    let ssh_bin = p.find_binary(BinaryKind::Ssh);
    let ssh_count = refresh::scan_ssh(store, &home, ssh_bin.as_deref())?;
    let rt = tokio::runtime::Runtime::new()?;
    let summary = rt.block_on(async {
        let profiles = refresh::profile_names(only).await?;
        Ok::<_, CoreError>(refresh::scan_aws(&profiles).await)
    })?;
    refresh::save_aws(store, &summary)?;
    for s in summary.sources.iter().filter(|s| s.error.is_some()) {
        let line = match &s.error {
            Some(CoreError::SsoExpired { profile }) => msg::sso_expired(profile),
            Some(e) => msg::scan_failed(&refresh::source_key(s), &e.to_string()),
            None => continue,
        };
        eprintln!("{line}");
    }
    eprintln!("{}", msg::scanned(ssh_count + summary.hosts.len()));
    Ok(())
}

fn connect(p: &impl Platform, id: &str, method: Option<Method>, print: bool) -> Result<()> {
    validate::host_id(id)?;
    let store = store(p)?;
    let hosts = store.load_hosts()?;
    let host = hosts
        .iter()
        .find(|h| h.id == id)
        .with_context(|| msg::unknown_host(id))?;
    let method = match method {
        Some(Method::Ssm) => ConnectMethod::SsmShell,
        Some(Method::Ssh) => ConnectMethod::Ssh,
        Some(Method::SshOverSsm) => ConnectMethod::SshOverSsm,
        None => connect::default_method(host, &hosts).context(msg::NOT_REACHABLE_VIA_SSM)?,
    };
    if method != ConnectMethod::Ssh && !matches!(host.source, HostSource::Ec2 { .. }) {
        bail!(msg::SSM_NOT_EC2);
    }
    let (kind, missing) = match method {
        ConnectMethod::SsmShell => (BinaryKind::SessionManagerPlugin, msg::PLUGIN_MISSING),
        ConnectMethod::Ssh | ConnectMethod::SshOverSsm => (BinaryKind::Ssh, msg::SSH_MISSING),
    };
    let program = p.find_binary(kind).context(missing)?;
    if method == ConnectMethod::SshOverSsm {
        let HostSource::Ec2 { profile, .. } = &host.source else {
            bail!(msg::SSM_NOT_EC2);
        };
        // ssh runs this same binary as the ProxyCommand.
        let ferry = std::env::current_exe()?.canonicalize()?;
        let user = connect::proxy_ssm::user(&store, profile)?;
        let inv = connect::proxy_ssm::invocation(&program, &ferry, host, &user)?;
        if print {
            println!("{}", inv.redacted());
            return Ok(());
        }
        let _ = store.record_connect(id, method);
        drop(store);
        return run_interactive(inv);
    }
    if print {
        let placeholder = Session::placeholder();
        let session = (method == ConnectMethod::SsmShell).then_some(&placeholder);
        println!(
            "{}",
            connect::invocation(method, &program, host, &hosts, session)?.redacted()
        );
        return Ok(());
    }
    let session = match method {
        ConnectMethod::SsmShell => Some(start_session(host)?),
        ConnectMethod::Ssh | ConnectMethod::SshOverSsm => None,
    };
    let inv = connect::invocation(method, &program, host, &hosts, session.as_ref())?;
    // History is best effort; a locked or read-only db must not block the connection.
    let _ = store.record_connect(id, method);
    drop(store);
    run_interactive(inv)
}

fn start_session(host: &Host) -> Result<Session> {
    let rt = tokio::runtime::Runtime::new()?;
    rt.block_on(connect::start_session(host)).map_err(|e| match &e {
        CoreError::SsoExpired { profile } => anyhow::anyhow!(msg::sso_expired(profile)),
        _ => e.into(),
    })
}

/// Runs the plugin or ssh in this terminal with inherited stdio and env (the user's own
/// session: TERM, SSH_AUTH_SOCK, AWS_CONFIG_FILE all matter here).
pub(crate) fn run_interactive(inv: Invocation) -> Result<()> {
    let mut cmd = Command::new(&inv.program);
    cmd.args(&inv.args).envs(inv.env);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // exec replaces ferry, so signals and the exit code belong to the child.
        Err(cmd.exec()).with_context(|| inv.program.display().to_string())
    }
    #[cfg(not(unix))]
    {
        // shortcut: Ctrl+C also reaches ferry on Windows; ignore console Ctrl events if it kills sessions early.
        let status = cmd.status().with_context(|| inv.program.display().to_string())?;
        std::process::exit(status.code().unwrap_or(1));
    }
}

fn login(p: &impl Platform, profile: &str) -> Result<()> {
    let profile = connect::profile_name(profile)?;
    let aws: PathBuf = p.find_binary(BinaryKind::AwsCli).context(msg::AWS_CLI_MISSING)?;
    let status = Command::new(&aws)
        .args(["sso", "login", "--profile", profile])
        .status()
        .with_context(|| aws.display().to_string())?;
    if !status.success() {
        bail!(msg::exited(status.code()));
    }
    Ok(())
}

/// Shows what Ferry detects on this machine.
fn doctor(p: &impl Platform) {
    println!("data dir: {}", p.data_dir().display());
    for kind in [
        BinaryKind::Ssh,
        BinaryKind::SessionManagerPlugin,
        BinaryKind::AwsCli,
    ] {
        match p.find_binary(kind) {
            Some(path) => println!("{kind:?}: {}", path.display()),
            None => println!("{kind:?}: not found"),
        }
    }
    println!("terminals: {:?}", p.installed_terminals());
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn cli_parses() {
        Cli::command().debug_assert();
        let c = Cli::try_parse_from(["ferry", "connect", "ssh:prod", "--method", "ssm", "--print"]).unwrap();
        assert!(matches!(
            c.cmd,
            Cmd::Connect {
                method: Some(Method::Ssm),
                print: true,
                ..
            }
        ));
        assert!(Cli::try_parse_from(["ferry", "connect", "x", "--method", "telnet"]).is_err());
        let c =
            Cli::try_parse_from(["ferry", "list", "--refresh", "--profile", "a", "--profile", "b"]).unwrap();
        assert!(matches!(c.cmd, Cmd::List { profiles, .. } if profiles == ["a", "b"]));
        assert!(Cli::try_parse_from(["ferry", "list", "--profile", "a"]).is_err());
        let c = Cli::try_parse_from([
            "ferry",
            "proxy-ssm",
            "i-0123abcd",
            "22",
            "--profile",
            "dev",
            "--region",
            "us-east-1",
        ])
        .unwrap();
        assert!(matches!(c.cmd, Cmd::ProxySsm { port: 22, ref profile, .. } if profile == "dev"));
        assert!(Cli::try_parse_from(["ferry", "proxy-ssm", "i-0123abcd", "22"]).is_err());
        let c = Cli::try_parse_from(["ferry", "login", "dev", "--native"]).unwrap();
        assert!(matches!(c.cmd, Cmd::Login { native: true, .. }));
        let c = Cli::try_parse_from(["ferry", "connect", "x", "--method", "ssh-over-ssm"]).unwrap();
        assert!(matches!(
            c.cmd,
            Cmd::Connect {
                method: Some(Method::SshOverSsm),
                ..
            }
        ));
    }
}
