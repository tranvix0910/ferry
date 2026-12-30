//! FFI surface for the native shells. See docs/PLAN.md §4.9.
//! Flat records and enums only (the C# generator is the constraint).

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, UNIX_EPOCH};

use ferry_core::CoreError;
use ferry_core::aws::profiles::{ProfileKind, load_profiles};
use ferry_core::connect::{self, ConnectMethod, Session};
use ferry_core::inventory::search::SearchIndex;
use ferry_core::inventory::{refresh, scan};
use ferry_core::model::{Host, HostId, HostOs, HostSource, HostState, SsmStatus};
use ferry_core::store::Store;
use ferry_core::validate;
use ferry_platform::{BinaryKind, Platform, TerminalKind};

uniffi::setup_scaffolding!();

#[uniffi::remote(Enum)]
pub enum HostState {
    Running,
    Stopped,
    Pending,
    Unknown,
}

#[uniffi::remote(Enum)]
pub enum SsmStatus {
    Online,
    ConnectionLost,
    NotManaged,
}

#[uniffi::remote(Enum)]
pub enum HostOs {
    Linux,
    Windows,
    MacOs,
    Unknown,
}

#[uniffi::remote(Enum)]
pub enum ProfileKind {
    SsoSession,
    Sso,
    CredentialProcess,
    AssumeRole,
    Static,
    Unknown,
}

#[uniffi::remote(Enum)]
pub enum ConnectMethod {
    SsmShell,
    Ssh,
    SshOverSsm,
}

/// Settings key for the terminal `connect` opens: a `TerminalKind` name such as `TerminalApp`.
pub const TERMINAL_SETTING: &str = "terminal";

/// How many recent hosts get a search boost.
const RECENT_LIMIT: usize = 20;

/// Kind and parameters of a failure; shells own the English copy (PLAN §7).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ErrorInfo {
    /// `SsoExpired`, `AwsConfig`, `Storage`, `Invalid`, or the AWS error code.
    pub code: String,
    pub message: String,
}

/// Events pushed from the core to the shell. Delivered on Rust threads.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum CoreEvent {
    HostsChanged,
    /// `done` of `total` refresh sources finished (SSH config counts as one, each AWS profile as one).
    ScanProgress {
        done: u32,
        total: u32,
    },
    /// A source failed during refresh. `source` is `ssh`, `<profile>` or `<profile>/<region>`.
    Error {
        source: String,
        error: ErrorInfo,
    },
    /// A tunnel's status changed.
    TunnelChanged {
        view: tunnels::TunnelView,
    },
    /// An SSO token expires within 15 minutes; sent once per token.
    SsoExpiring {
        profile: String,
        minutes_left: u32,
    },
    /// Native SSO sign-in is waiting for the user to approve `user_code` at `verification_uri`.
    DeviceCode {
        profile: String,
        user_code: String,
        verification_uri: String,
    },
}

#[uniffi::export(with_foreign)]
pub trait EventListener: Send + Sync {
    fn on_event(&self, event: CoreEvent);
}

/// Error kinds for shells; each shell owns the user-facing copy.
#[derive(Debug, thiserror::Error, PartialEq, Eq, uniffi::Error)]
pub enum FfiError {
    #[error("invalid {field}: {value:?}")]
    Invalid { field: String, value: String },
    #[error("SSO session expired for profile {profile}")]
    SsoExpired { profile: String },
    #[error("AWS error {code}: {message}")]
    Aws { code: String, message: String },
    #[error("AWS config error: {message}")]
    AwsConfig { message: String },
    #[error("storage error: {message}")]
    Storage { message: String },
    #[error("unknown host {id}")]
    UnknownHost { id: String },
    #[error("{id} is not reachable via SSM")]
    NotReachableViaSsm { id: String },
    /// `ssh`, `session-manager-plugin`, `aws`, `ferry` or `terminal`.
    #[error("{binary} not found")]
    MissingBinary { binary: String },
    #[error("{message}")]
    Io { message: String },
    /// `pid` 0 and empty `by` when the OS does not say who holds the port.
    #[error("port {port} is in use by {by} ({pid})")]
    PortInUse { port: u16, by: String, pid: u32 },
    /// `kind`: see `ferry_core::sftp::SftpError`, plus `Password` (ssh would have to prompt).
    #[error("sftp {kind}: {detail}")]
    Sftp { kind: String, detail: String },
}

impl From<CoreError> for FfiError {
    fn from(e: CoreError) -> Self {
        match e {
            CoreError::Invalid { field, value } => FfiError::Invalid {
                field: field.to_owned(),
                value,
            },
            CoreError::SsoExpired { profile } => FfiError::SsoExpired { profile },
            CoreError::Aws { code, message } => FfiError::Aws { code, message },
            CoreError::AwsConfig(message) => FfiError::AwsConfig { message },
            CoreError::Storage(message) => FfiError::Storage { message },
        }
    }
}

/// The `ferry connect --method` value.
fn method_flag(method: ConnectMethod) -> &'static str {
    match method {
        ConnectMethod::SsmShell => "ssm",
        ConnectMethod::Ssh => "ssh",
        ConnectMethod::SshOverSsm => "ssh-over-ssm",
    }
}

fn io_err(e: impl std::fmt::Display) -> FfiError {
    FfiError::Io {
        message: e.to_string(),
    }
}

fn error_info(e: &CoreError) -> ErrorInfo {
    let code = match e {
        CoreError::Invalid { .. } => "Invalid",
        CoreError::SsoExpired { .. } => "SsoExpired",
        CoreError::Aws { code, .. } => code,
        CoreError::AwsConfig(_) => "AwsConfig",
        CoreError::Storage(_) => "Storage",
    };
    ErrorInfo {
        code: code.to_owned(),
        message: e.to_string(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AwsProfile {
    pub name: String,
    pub kind: ProfileKind,
    pub region: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum RefreshScope {
    All,
    Ssh,
    /// Empty `profiles` scans every configured profile.
    Aws {
        profiles: Vec<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SourceStatus {
    pub source: String,
    pub host_count: u32,
    pub error: Option<ErrorInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ScanSummary {
    pub host_count: u32,
    pub sources: Vec<SourceStatus>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum HostKind {
    Ec2,
    Ssh,
    Manual,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum HostFilter {
    All,
    Recent,
    Ec2,
    Ssh,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct HostSummary {
    pub id: String,
    pub name: String,
    pub kind: HostKind,
    pub state: HostState,
    pub ssm: SsmStatus,
    pub os: HostOs,
    /// Private IP, else public DNS, else public IP.
    pub address: Option<String>,
    pub profile: Option<String>,
    pub region: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Tag {
    pub key: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct HostDetail {
    pub summary: HostSummary,
    pub account_id: Option<String>,
    pub instance_id: Option<String>,
    pub vpc_id: Option<String>,
    pub subnet_id: Option<String>,
    pub alias: Option<String>,
    pub hostname: Option<String>,
    pub user: Option<String>,
    pub port: Option<u16>,
    pub private_ip: Option<String>,
    pub public_ip: Option<String>,
    pub public_dns: Option<String>,
    pub tags: Vec<Tag>,
    pub last_seen_unix: i64,
    /// `None` means "Not reachable via SSM" (PLAN §4.6).
    pub default_method: Option<ConnectMethod>,
}

fn kind(h: &Host) -> HostKind {
    match h.source {
        HostSource::Ec2 { .. } => HostKind::Ec2,
        HostSource::SshConfig { .. } => HostKind::Ssh,
        HostSource::Manual { .. } => HostKind::Manual,
    }
}

fn summary(h: &Host) -> HostSummary {
    let a = &h.addresses;
    let (profile, region) = match &h.source {
        HostSource::Ec2 { profile, region, .. } => (Some(profile.clone()), Some(region.clone())),
        _ => (None, None),
    };
    HostSummary {
        id: h.id.clone(),
        name: h.name.clone(),
        kind: kind(h),
        state: h.state,
        ssm: h.ssm,
        os: h.os,
        address: [&a.private_ip, &a.public_dns, &a.public_ip]
            .into_iter()
            .flatten()
            .find(|s| !s.is_empty())
            .cloned(),
        profile,
        region,
    }
}

fn detail(h: &Host, hosts: &[Host], ec2: ConnectMethod) -> HostDetail {
    let mut d = HostDetail {
        summary: summary(h),
        account_id: None,
        instance_id: None,
        vpc_id: None,
        subnet_id: None,
        alias: None,
        hostname: None,
        user: None,
        port: None,
        private_ip: h.addresses.private_ip.clone(),
        public_ip: h.addresses.public_ip.clone(),
        public_dns: h.addresses.public_dns.clone(),
        tags: h
            .tags
            .iter()
            .map(|(key, value)| Tag {
                key: key.clone(),
                value: value.clone(),
            })
            .collect(),
        last_seen_unix: h
            .last_seen
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64),
        default_method: connect::default_method(h, hosts, ec2),
    };
    match &h.source {
        HostSource::Ec2 {
            account_id,
            instance_id,
            vpc_id,
            subnet_id,
            ..
        } => {
            d.account_id = Some(account_id.clone());
            d.instance_id = Some(instance_id.clone());
            d.vpc_id = vpc_id.clone();
            d.subnet_id = subnet_id.clone();
        }
        HostSource::SshConfig { alias } => d.alias = Some(alias.clone()),
        HostSource::Manual {
            hostname, user, port, ..
        } => {
            d.hostname = Some(hostname.clone());
            d.user = user.clone();
            d.port = Some(*port);
        }
    }
    d
}

/// Cached hosts plus their search index, rebuilt whenever the cache or history changes.
struct Inventory {
    hosts: Vec<Host>,
    recent: Vec<HostId>,
    index: SearchIndex,
}

impl Inventory {
    fn load(store: &Store) -> Result<Self, CoreError> {
        let hosts = store.load_hosts()?;
        let recent = store.recent_hosts(RECENT_LIMIT)?;
        // Favorites first so they outrank recent hosts.
        let index = SearchIndex::new(&hosts, &store.boosted_hosts(RECENT_LIMIT)?);
        Ok(Self { hosts, recent, index })
    }

    fn host(&self, id: &str) -> Result<&Host, FfiError> {
        self.hosts
            .iter()
            .find(|h| h.id == id)
            .ok_or_else(|| FfiError::UnknownHost { id: id.to_owned() })
    }

    /// The method to use: `requested`, else the PLAN §4.6 default. SSM needs an EC2 host.
    fn method(
        &self,
        host: &Host,
        requested: Option<ConnectMethod>,
        ec2: ConnectMethod,
    ) -> Result<ConnectMethod, FfiError> {
        let method = match requested {
            Some(m) => m,
            None => connect::default_method(host, &self.hosts, ec2)
                .ok_or_else(|| FfiError::NotReachableViaSsm { id: host.id.clone() })?,
        };
        if method != ConnectMethod::Ssh && !matches!(host.source, HostSource::Ec2 { .. }) {
            return Err(FfiError::Invalid {
                field: "method".into(),
                value: format!("{method:?}"),
            });
        }
        Ok(method)
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The bundled `ferry` CLI: `Contents/Helpers/ferry` in the macOS app, next to the exe on Windows.
fn ferry_cli() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    [
        dir.join("../Helpers/ferry"),
        dir.join("ferry"),
        dir.join("ferry.exe"),
    ]
    .into_iter()
    .find(|p| p.is_file())
    .and_then(|p| p.canonicalize().ok())
}

#[derive(uniffi::Object)]
pub struct FerryCore {
    listener: Arc<dyn EventListener>,
    platform: ferry_platform::Current,
    store: Mutex<Store>,
    inventory: Mutex<Inventory>,
    /// One refresh at a time; a second call waits and then scans again.
    refreshing: tokio::sync::Mutex<()>,
    tunnels: tunnels::Tunnels,
    /// Holds `mux/`, the ssh control sockets of in-app SSH-over-SSM tabs.
    data_dir: PathBuf,
}

impl FerryCore {
    fn open(listener: Arc<dyn EventListener>, data_dir: &Path) -> Result<Arc<Self>, FfiError> {
        let store = Store::open(data_dir)?;
        let inventory = Inventory::load(&store)?;
        let tunnels = tunnels::Tunnels::open(&listener, data_dir)?;
        Ok(Arc::new(Self {
            listener,
            platform: ferry_platform::Current,
            store: Mutex::new(store),
            inventory: Mutex::new(inventory),
            refreshing: tokio::sync::Mutex::new(()),
            tunnels,
            data_dir: data_dir.to_owned(),
        }))
    }

    /// The `connect.ec2` setting. Read it before locking the inventory (lock order: inventory, store).
    fn ec2_method(&self) -> ConnectMethod {
        connect::ec2_method(&lock(&self.store)).unwrap_or(ConnectMethod::SshOverSsm)
    }

    fn reload(&self) -> Result<(), FfiError> {
        let inv = Inventory::load(&lock(&self.store))?;
        *lock(&self.inventory) = inv;
        Ok(())
    }

    fn report(&self, source: &str, e: &CoreError) {
        self.listener.on_event(CoreEvent::Error {
            source: source.to_owned(),
            error: error_info(e),
        });
    }

    fn terminal(&self) -> Result<TerminalKind, FfiError> {
        let installed = self.platform.installed_terminals();
        let wanted = lock(&self.store).setting(TERMINAL_SETTING)?;
        wanted
            .and_then(|w| installed.iter().find(|t| format!("{t:?}") == w).copied())
            .or_else(|| installed.first().copied())
            .ok_or_else(|| FfiError::MissingBinary {
                binary: "terminal".into(),
            })
    }

    async fn scan_ssh(self: &Arc<Self>) -> Result<SourceStatus, FfiError> {
        let this = self.clone();
        let res = tokio::task::spawn_blocking(move || {
            let home =
                refresh::home_dir().ok_or_else(|| CoreError::AwsConfig("home directory not found".into()))?;
            let ssh = this.binary(BinaryKind::Ssh);
            refresh::scan_ssh(&mut lock(&this.store), &home, ssh.as_deref())
        })
        .await
        .map_err(io_err)?;
        let status = match &res {
            Ok(n) => SourceStatus {
                source: "ssh".into(),
                host_count: *n as u32,
                error: None,
            },
            Err(e) => {
                self.report("ssh", e);
                let _ = lock(&self.store).set_scan_status("ssh", Some(&e.to_string()));
                SourceStatus {
                    source: "ssh".into(),
                    host_count: 0,
                    error: Some(error_info(e)),
                }
            }
        };
        Ok(status)
    }

    /// Saves one profile's scan and reports its failing sources.
    fn save_profile(
        &self,
        summary: &ferry_core::inventory::scan::ScanSummary,
    ) -> Result<Vec<SourceStatus>, FfiError> {
        refresh::save_aws(&mut lock(&self.store), summary)?;
        Ok(summary
            .sources
            .iter()
            .map(|s| {
                let source = refresh::source_key(s);
                if let Some(e) = &s.error {
                    self.report(&source, e);
                }
                SourceStatus {
                    source,
                    host_count: s.host_count as u32,
                    error: s.error.as_ref().map(error_info),
                }
            })
            .collect())
    }
}

#[uniffi::export(async_runtime = "tokio")]
impl FerryCore {
    /// Opens the store in the platform data dir and loads the cached hosts.
    #[uniffi::constructor]
    pub fn new(listener: Arc<dyn EventListener>) -> Result<Arc<Self>, FfiError> {
        let core = Self::open(listener, &ferry_platform::Current.data_dir())?;
        core.tunnels.launch();
        Ok(core)
    }

    /// AWS profiles from `~/.aws/config` and `~/.aws/credentials`, sorted by name.
    pub async fn profiles(&self) -> Result<Vec<AwsProfile>, FfiError> {
        Ok(load_profiles()
            .await?
            .into_iter()
            .map(|p| AwsProfile {
                name: p.name,
                kind: p.kind,
                region: p.region,
            })
            .collect())
    }

    /// Scans `scope` into the cache. Failing sources are reported in the summary and as
    /// `CoreEvent::Error`; only a broken store or config fails the call.
    pub async fn refresh(self: Arc<Self>, scope: RefreshScope) -> Result<ScanSummary, FfiError> {
        let _guard = self.refreshing.lock().await;
        let (ssh, profiles) = match scope {
            RefreshScope::All => (true, refresh::profile_names(&[]).await?),
            RefreshScope::Ssh => (true, Vec::new()),
            RefreshScope::Aws { profiles } => (false, refresh::profile_names(&profiles).await?),
        };
        // `aws.scan.<profile>` / `aws.regions.<profile>` from Settings narrow the AWS part.
        let targets = refresh::scan_targets(&lock(&self.store), &profiles)?;
        let total = u32::from(ssh) + targets.len() as u32;
        let mut done = 0;
        let mut sources = Vec::new();
        let progress = |done: u32| CoreEvent::ScanProgress { done, total };

        if ssh {
            sources.push(self.scan_ssh().await?);
            self.reload()?;
            done += 1;
            self.listener.on_event(progress(done));
            self.listener.on_event(CoreEvent::HostsChanged);
        }

        // Profiles run concurrently under one request budget; each one saves as soon as it finishes.
        let sem = Arc::new(tokio::sync::Semaphore::new(scan::CONCURRENCY));
        let mut set = tokio::task::JoinSet::new();
        for (p, regions) in targets {
            let sem = sem.clone();
            set.spawn(async move { refresh::scan_profile(&p, regions, sem).await });
        }
        while let Some(joined) = set.join_next().await {
            let summary = joined.map_err(io_err)?;
            sources.extend(self.save_profile(&summary)?);
            self.reload()?;
            done += 1;
            self.listener.on_event(progress(done));
            self.listener.on_event(CoreEvent::HostsChanged);
        }
        let host_count = lock(&self.inventory).hosts.len() as u32;
        Ok(ScanSummary { host_count, sources })
    }

    /// Fuzzy search over cached hosts, best first. An empty query lists recent hosts first.
    pub fn search(&self, query: String, filter: HostFilter, limit: u32) -> Vec<HostSummary> {
        let mut guard = lock(&self.inventory);
        let inv = &mut *guard;
        let all = inv.hosts.len();
        inv.index
            .search(&query, all)
            .into_iter()
            .map(|i| &inv.hosts[i])
            .filter(|h| match filter {
                HostFilter::All => true,
                HostFilter::Recent => inv.recent.contains(&h.id),
                HostFilter::Ec2 => kind(h) == HostKind::Ec2,
                HostFilter::Ssh => kind(h) == HostKind::Ssh,
            })
            .take(limit as usize)
            .map(summary)
            .collect()
    }

    /// Recently connected hosts, newest first.
    pub fn recent_hosts(&self, limit: u32) -> Vec<HostSummary> {
        let inv = lock(&self.inventory);
        inv.recent
            .iter()
            .filter_map(|id| inv.hosts.iter().find(|h| &h.id == id))
            .take(limit as usize)
            .map(summary)
            .collect()
    }

    pub fn host_detail(&self, id: String) -> Option<HostDetail> {
        let ec2 = self.ec2_method();
        let inv = lock(&self.inventory);
        inv.host(&id).ok().map(|h| detail(h, &inv.hosts, ec2))
    }

    /// Opens the configured terminal running `ferry connect <id> --method <m>`.
    pub async fn connect(self: Arc<Self>, id: String, method: Option<ConnectMethod>) -> Result<(), FfiError> {
        validate::host_id(&id)?;
        let ec2 = self.ec2_method();
        let method = {
            let inv = lock(&self.inventory);
            let host = inv.host(&id)?;
            inv.method(host, method, ec2)?
        };
        let ferry = ferry_cli().ok_or_else(|| FfiError::MissingBinary {
            binary: "ferry".into(),
        })?;
        let term = self.terminal()?;
        let flag = method_flag(method);
        let args = [ferry.to_string_lossy().as_ref(), "connect", &id, "--method", flag].map(String::from);
        let this = self.clone();
        tokio::task::spawn_blocking(move || this.platform.open_terminal(term, &args))
            .await
            .map_err(io_err)?
            .map_err(io_err)?;
        // History is best effort; a locked db must not fail a connection that already opened.
        if lock(&self.store).record_connect(&id, method).is_ok() {
            let _ = self.reload();
        }
        Ok(())
    }

    /// The command `connect` would run, with session values redacted. Never calls StartSession.
    pub fn connect_command(&self, id: String, method: Option<ConnectMethod>) -> Result<String, FfiError> {
        validate::host_id(&id)?;
        let ec2 = self.ec2_method();
        let inv = lock(&self.inventory);
        let host = inv.host(&id)?;
        let method = inv.method(host, method, ec2)?;
        if method == ConnectMethod::SshOverSsm {
            return self.ssh_over_ssm_command(host);
        }
        let (kind, name) = match method {
            ConnectMethod::SsmShell => (BinaryKind::SessionManagerPlugin, "session-manager-plugin"),
            ConnectMethod::Ssh | ConnectMethod::SshOverSsm => (BinaryKind::Ssh, "ssh"),
        };
        let program = self
            .binary(kind)
            .ok_or_else(|| FfiError::MissingBinary { binary: name.into() })?;
        let placeholder = Session::placeholder();
        let session = (method == ConnectMethod::SsmShell).then_some(&placeholder);
        Ok(connect::invocation(method, &program, host, &inv.hosts, session)?.redacted())
    }

    /// Runs `aws sso login --profile <profile>`; the AWS CLI opens the browser.
    pub async fn sso_login(&self, profile: String) -> Result<(), FfiError> {
        connect::profile_name(&profile)?;
        let aws = self
            .binary(BinaryKind::AwsCli)
            .ok_or_else(|| FfiError::MissingBinary { binary: "aws".into() })?;
        let status = tokio::task::spawn_blocking(move || {
            std::process::Command::new(aws)
                .args(["sso", "login", "--profile", &profile])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
        })
        .await
        .map_err(io_err)?
        .map_err(io_err)?;
        if status.success() {
            Ok(())
        } else {
            Err(io_err(format!("aws sso login exited with {status}")))
        }
    }

    pub fn setting(&self, key: String) -> Result<Option<String>, FfiError> {
        Ok(lock(&self.store).setting(&key)?)
    }

    pub fn set_setting(&self, key: String, value: String) -> Result<(), FfiError> {
        Ok(lock(&self.store).set_setting(&key, &value)?)
    }

    /// Stops every tunnel and waits for an in-flight refresh. Call before quitting.
    pub async fn shutdown(&self) {
        self.tunnels.stop_all().await;
        drop(self.refreshing.lock().await);
    }

    /// Spike: greets `name`, fires one `HostsChanged` event. Rejects empty names.
    pub fn hello(&self, name: String) -> Result<String, FfiError> {
        if name.is_empty() {
            return Err(CoreError::Invalid {
                field: "name",
                value: name,
            }
            .into());
        }
        self.listener.on_event(CoreEvent::HostsChanged);
        Ok(format!("Hello, {name}!"))
    }

    /// Spike: proves async across the FFI on the tokio runtime.
    pub async fn ping(&self, delay_ms: u64) -> String {
        tokio::time::sleep(Duration::from_millis(delay_ms)).await;
        format!("pong after {delay_ms} ms")
    }
}

mod library;
mod power;
mod profiles;
mod settings_ext;
mod sftp;
mod ssh;
mod sso;
mod tunnels;

#[cfg(test)]
mod tests;
