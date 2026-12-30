//! Tunnel presets and the tunnel supervisor (docs/PLAN.md §4.7).
//! One tokio task per running tunnel owns one child. The OS side lives behind [`Spawner`],
//! so tests drive the supervisor with fake children.

use std::collections::HashMap;
use std::future::Future;
use std::hash::{BuildHasher, Hasher, RandomState};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tokio::runtime::Handle;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::CoreError;
use crate::store::Store;
use crate::validate;

pub mod sso;
#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TunnelMethod {
    Ssm,
    Ssh,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TunnelPreset {
    /// UUID; empty when saving a new preset.
    pub id: String,
    pub name: String,
    pub via_host_id: String,
    pub method: TunnelMethod,
    /// Always bound on 127.0.0.1.
    pub local_port: u16,
    /// `None`: the via host itself (SSM: `AWS-StartPortForwardingSession`, SSH: `localhost`).
    pub remote_host: Option<String>,
    pub remote_port: u16,
    pub auto_reconnect: bool,
    pub start_on_launch: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TunnelStatus {
    Stopped,
    Starting,
    Up {
        since_unix: i64,
    },
    Reconnecting {
        attempt: u32,
        next_in_secs: u32,
    },
    /// `kind`: `PortInUse`, `SsoExpired`, `Auth`, `HostKey`, `AccessDenied`, `MissingBinary`,
    /// `Invalid`, `Exited` or an AWS error code.
    Failed {
        kind: String,
        detail: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortOwner {
    pub pid: u32,
    pub name: String,
}

/// Why a tunnel attempt ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// SSM idle timeout or max session duration: reconnect silently.
    NormalEnd,
    /// Network or remote failure: reconnect with backoff.
    Retry(String),
    /// Credentials need a new SSO sign-in: stop retrying.
    SsoExpired { profile: String },
    /// Retrying cannot help.
    Fatal { kind: String, detail: String },
}

impl From<CoreError> for Outcome {
    fn from(e: CoreError) -> Self {
        let fatal = |kind: &str, detail: String| Outcome::Fatal {
            kind: kind.into(),
            detail,
        };
        match e {
            CoreError::SsoExpired { profile } => Outcome::SsoExpired { profile },
            CoreError::Aws { code, message }
                if code.contains("AccessDenied") || code == "TargetNotConnected" =>
            {
                fatal(&code, message)
            }
            CoreError::Aws { message, .. } => Outcome::Retry(message),
            e => fatal("Invalid", e.to_string()),
        }
    }
}

/// A running tunnel process.
pub trait TunnelChild: Send + Sync + 'static {
    fn pid(&self) -> u32;
    /// Command name recorded in `tunnel_pids`, e.g. `ssh`.
    fn name(&self) -> String;
    /// `Some(success)` once the process has exited.
    fn exited(&self) -> Option<bool>;
    /// Graceful terminate, wait up to 3 s, then force kill. Blocks.
    fn kill(&self);
}

pub struct Spawned<C> {
    pub child: C,
    /// Stderr lines; the sender drops at EOF.
    pub stderr: mpsc::UnboundedReceiver<String>,
    /// AWS profile behind an SSM tunnel, for `SsoExpired`.
    pub profile: Option<String>,
}

/// Builds and runs tunnel processes. The real one lives in `ferry-platform`.
pub trait Spawner: Send + Sync + 'static {
    type Child: TunnelChild;
    /// Stop drops this future: it must not hold a started child across an await.
    fn spawn(
        &self,
        preset: &TunnelPreset,
    ) -> impl Future<Output = Result<Spawned<Self::Child>, Outcome>> + Send;
    fn port_owner(&self, port: u16) -> Option<PortOwner>;
    /// Command name of a live process, `None` if it is gone.
    fn process_name(&self, pid: u32) -> Option<String>;
    /// Graceful terminate, wait up to 3 s, then force kill the process (tree). Blocks.
    fn kill_pid(&self, pid: u32);
}

/// What the supervisor reports to its owner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TunnelEvent {
    Status {
        preset: TunnelPreset,
        status: TunnelStatus,
    },
    SsoExpired {
        profile: String,
    },
    /// A child started (`Some((pid, name))`) or ended (`None`); the owner records it in `tunnel_pids`.
    Pid {
        id: String,
        pid: Option<(u32, String)>,
    },
}

pub type Sink = Arc<dyn Fn(TunnelEvent) + Send + Sync>;

#[derive(Clone)]
pub struct Config {
    /// How often to check the child for exit and the port for readiness.
    pub poll: Duration,
    /// A child that stays alive this long counts as up even if its port check never passed.
    pub up_after: Duration,
    /// Returns a value in `[0, 1)` for backoff jitter.
    pub jitter: Arc<dyn Fn() -> f64 + Send + Sync>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            poll: Duration::from_millis(500),
            up_after: Duration::from_secs(10),
            jitter: Arc::new(|| (random_u64() >> 11) as f64 / (1u64 << 53) as f64),
        }
    }
}

/// 1, 2, 4 … 60 s, scaled by 0.75–1.25 with `jitter` in `[0, 1)`, never above 60 s.
pub fn backoff(attempt: u32, jitter: f64) -> Duration {
    let base = 2f64.powi(attempt.saturating_sub(1).min(6) as i32).min(60.0);
    Duration::from_secs_f64((base * (0.75 + 0.5 * jitter.clamp(0.0, 1.0))).min(60.0))
}

/// Classifies how a child ended from its last stderr lines and exit status.
pub fn classify(method: TunnelMethod, lines: &[String], success: bool, profile: Option<&str>) -> Outcome {
    let has = |needles: &[&str]| {
        lines.iter().rev().find(|l| {
            let l = l.to_ascii_lowercase();
            needles.iter().any(|n| l.contains(n))
        })
    };
    let fatal = |kind: &str, line: &String| Outcome::Fatal {
        kind: kind.into(),
        detail: line.trim().to_owned(),
    };
    if has(&[
        "expiredtoken",
        "security token included in the request is expired",
        "token has expired",
        "sso session",
    ])
    .is_some()
    {
        return Outcome::SsoExpired {
            profile: profile.unwrap_or_default().to_owned(),
        };
    }
    if let Some(l) = has(&[
        "address already in use",
        "cannot listen to port",
        "could not request local forwarding",
        "bind: ",
    ]) {
        return fatal("PortInUse", l);
    }
    if let Some(l) = has(&["accessdenied", "not authorized"]) {
        return fatal("AccessDenied", l);
    }
    if method == TunnelMethod::Ssh {
        if let Some(l) = has(&["permission denied", "too many authentication failures"]) {
            return fatal("Auth", l);
        }
        if let Some(l) = has(&[
            "host key verification failed",
            "remote host identification has changed",
        ]) {
            return fatal("HostKey", l);
        }
    }
    let ended = has(&[
        "idle",
        "timed out",
        "max session duration",
        "session terminated",
        "exiting session",
    ]);
    if method == TunnelMethod::Ssm && (ended.is_some() || success) {
        return Outcome::NormalEnd;
    }
    Outcome::Retry(lines.last().map(|l| l.trim().to_owned()).unwrap_or_default())
}

/// Validates a preset before it is saved or started; every field may reach a command line.
pub fn check_preset(p: &TunnelPreset) -> Result<(), CoreError> {
    let invalid = |field, value: &str| CoreError::Invalid {
        field,
        value: value.to_owned(),
    };
    if p.name.trim().is_empty() || p.name.len() > 100 || p.name.chars().any(char::is_control) {
        return Err(invalid("name", &p.name));
    }
    validate::host_id(&p.via_host_id)?;
    if p.method == TunnelMethod::Ssm && !p.via_host_id.starts_with("aws:") {
        return Err(invalid("method", "Ssm"));
    }
    validate::port(p.local_port.into())?;
    validate::port(p.remote_port.into())?;
    if let Some(h) = &p.remote_host {
        remote_host(h)?;
    }
    Ok(())
}

/// DNS name or IPv4 address: `[A-Za-z0-9._-]`, no leading `-`. Goes into `-L` and SSM parameters.
pub fn remote_host(s: &str) -> Result<&str, CoreError> {
    let ok = !s.is_empty()
        && s.len() <= 253
        && !s.starts_with('-')
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b));
    if ok {
        Ok(s)
    } else {
        Err(CoreError::Invalid {
            field: "remote host",
            value: s.to_owned(),
        })
    }
}

/// `ssh` arguments placed before the destination (PLAN §4.7).
pub fn ssh_forward_args(p: &TunnelPreset) -> Result<Vec<String>, CoreError> {
    check_preset(p)?;
    let host = p.remote_host.as_deref().unwrap_or("localhost");
    Ok([
        "-N",
        "-o",
        "ExitOnForwardFailure=yes",
        "-o",
        "ServerAliveInterval=15",
        "-o",
        "ServerAliveCountMax=3",
        "-L",
    ]
    .into_iter()
    .map(String::from)
    .chain([format!("127.0.0.1:{}:{host}:{}", p.local_port, p.remote_port)])
    .collect())
}

/// SSM document and parameters for a port-forward preset.
pub fn ssm_document(p: &TunnelPreset) -> Result<crate::connect::SessionDoc, CoreError> {
    check_preset(p)?;
    let mut parameters = vec![
        ("portNumber".to_owned(), p.remote_port.to_string()),
        ("localPortNumber".to_owned(), p.local_port.to_string()),
    ];
    let name = match &p.remote_host {
        Some(h) => {
            parameters.push(("host".into(), h.clone()));
            "AWS-StartPortForwardingSessionToRemoteHost"
        }
        None => "AWS-StartPortForwardingSession",
    };
    Ok(crate::connect::SessionDoc { name, parameters })
}

fn random_u64() -> u64 {
    let mut h = RandomState::new().build_hasher();
    h.write_u128(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos(),
    );
    h.finish()
}

/// A random (version 4) UUID string for new presets.
pub fn new_id() -> String {
    let (a, b) = (random_u64(), random_u64());
    let a = (a & !0xf000) | 0x4000; // version 4
    let b = (b & !(0b11 << 62)) | (0b10 << 62); // RFC 4122 variant
    format!(
        "{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
        a >> 32,
        (a >> 16) & 0xffff,
        a & 0xffff,
        b >> 48,
        b & 0xffff_ffff_ffff
    )
}

/// Can we bind 127.0.0.1:`port` right now?
pub fn port_free(port: u16) -> bool {
    TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, port))).is_ok()
}

/// `Some` if `port` is taken; the owner is unknown (`pid` 0, empty name) when the OS does not say.
pub fn port_conflict(spawner: &impl Spawner, port: u16) -> Option<PortOwner> {
    // lsof also catches a wildcard listener that macOS lets us bind next to.
    let owner = spawner.port_owner(port);
    if owner.is_some() || !port_free(port) {
        Some(owner.unwrap_or(PortOwner {
            pid: 0,
            name: String::new(),
        }))
    } else {
        None
    }
}

/// Kills tunnel children left by a crashed Ferry: only when their owner process is gone and
/// the PID still runs the recorded command. Returns the ids of those presets (to restart them).
pub fn kill_orphans(store: &Store, spawner: &impl Spawner) -> Result<Vec<String>, CoreError> {
    let mut orphaned = Vec::new();
    for row in store.tunnel_pids()? {
        if spawner.process_name(row.owner_pid).is_some() {
            continue; // a live Ferry (app or CLI) still owns it
        }
        if spawner.process_name(row.pid).as_deref() == Some(row.name.as_str()) {
            spawner.kill_pid(row.pid);
        }
        store.clear_tunnel_pid(&row.preset_id)?;
        orphaned.push(row.preset_id);
    }
    Ok(orphaned)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortInUse {
    pub port: u16,
    pub by: PortOwner,
}

enum Ctl {
    Stop,
    Probe,
}

struct Running {
    ctl: mpsc::UnboundedSender<Ctl>,
    task: JoinHandle<()>,
}

struct Shared<S> {
    spawner: S,
    config: Config,
    sink: Sink,
    status: Mutex<HashMap<String, TunnelStatus>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

impl<S: Spawner> Shared<S> {
    fn set(&self, preset: &TunnelPreset, status: TunnelStatus) {
        lock(&self.status).insert(preset.id.clone(), status.clone());
        (self.sink)(TunnelEvent::Status {
            preset: preset.clone(),
            status,
        });
    }
}

/// Runs tunnels on `rt`, one task each.
pub struct Supervisor<S: Spawner> {
    shared: Arc<Shared<S>>,
    rt: Handle,
    running: Mutex<HashMap<String, Running>>,
}

impl<S: Spawner> Supervisor<S> {
    pub fn new(spawner: S, rt: Handle, config: Config, sink: Sink) -> Self {
        Self {
            shared: Arc::new(Shared {
                spawner,
                config,
                sink,
                status: Mutex::new(HashMap::new()),
            }),
            rt,
            running: Mutex::new(HashMap::new()),
        }
    }

    pub fn spawner(&self) -> &S {
        &self.shared.spawner
    }

    pub fn status(&self, id: &str) -> TunnelStatus {
        lock(&self.shared.status)
            .get(id)
            .cloned()
            .unwrap_or(TunnelStatus::Stopped)
    }

    /// Starts `preset` unless it already runs. A busy local port fails right away.
    pub fn start(&self, preset: TunnelPreset) -> Result<(), PortInUse> {
        let mut running = lock(&self.running);
        if running.get(&preset.id).is_some_and(|r| !r.task.is_finished()) {
            return Ok(());
        }
        if let Some(by) = port_conflict(&self.shared.spawner, preset.local_port) {
            self.shared.set(&preset, port_in_use(&by));
            return Err(PortInUse {
                port: preset.local_port,
                by,
            });
        }
        self.shared.set(&preset, TunnelStatus::Starting);
        let (tx, rx) = mpsc::unbounded_channel();
        let id = preset.id.clone();
        let task = self.rt.spawn(run(self.shared.clone(), preset, rx));
        running.insert(id, Running { ctl: tx, task });
        Ok(())
    }

    /// Stops the tunnel and waits for its child to end.
    pub async fn stop(&self, id: &str) {
        let r = lock(&self.running).remove(id);
        if let Some(r) = r {
            let _ = r.ctl.send(Ctl::Stop);
            let _ = r.task.await;
        }
    }

    /// Stops every tunnel concurrently (quit).
    pub async fn stop_all(&self) {
        let all: Vec<Running> = lock(&self.running).drain().map(|(_, r)| r).collect();
        for r in &all {
            let _ = r.ctl.send(Ctl::Stop);
        }
        for r in all {
            let _ = r.task.await;
        }
    }

    /// After wake or a network change: probe each tunnel once and retry waiting ones now.
    pub fn network_changed(&self) {
        for r in lock(&self.running).values() {
            let _ = r.ctl.send(Ctl::Probe);
        }
    }

    /// Ids of tunnels with a live task.
    pub fn running_ids(&self) -> Vec<String> {
        lock(&self.running)
            .iter()
            .filter(|(_, r)| !r.task.is_finished())
            .map(|(id, _)| id.clone())
            .collect()
    }
}

fn port_in_use(by: &PortOwner) -> TunnelStatus {
    TunnelStatus::Failed {
        kind: "PortInUse".into(),
        detail: by.name.clone(),
    }
}

enum Watch {
    Stopped,
    Ended { outcome: Outcome, was_up: bool },
}

async fn run<S: Spawner>(sh: Arc<Shared<S>>, preset: TunnelPreset, mut ctl: mpsc::UnboundedReceiver<Ctl>) {
    let mut attempt = 0u32;
    let mut first = true;
    loop {
        if !first {
            if let Some(by) = port_conflict(&sh.spawner, preset.local_port) {
                return sh.set(&preset, port_in_use(&by));
            }
            sh.set(&preset, TunnelStatus::Starting);
        }
        first = false;
        // `StartSession` can hang on a bad network, so Stop must work while it is in flight.
        let spawned = {
            let mut spawn = std::pin::pin!(sh.spawner.spawn(&preset));
            loop {
                tokio::select! {
                    r = &mut spawn => break r,
                    c = ctl.recv() => match c {
                        Some(Ctl::Probe) => {}
                        Some(Ctl::Stop) | None => return sh.set(&preset, TunnelStatus::Stopped),
                    },
                }
            }
        };
        let (outcome, was_up) = match spawned {
            Err(o) => (o, false),
            Ok(sp) => match watch(&sh, &preset, sp, &mut ctl).await {
                Watch::Stopped => return sh.set(&preset, TunnelStatus::Stopped),
                Watch::Ended { outcome, was_up } => (outcome, was_up),
            },
        };
        if was_up {
            attempt = 0;
        }
        let detail = match outcome {
            // An immediate "normal" end is a failure, else a broken plugin would spin.
            Outcome::NormalEnd if was_up && preset.auto_reconnect => continue,
            Outcome::NormalEnd if was_up => return sh.set(&preset, TunnelStatus::Stopped),
            Outcome::NormalEnd => String::new(),
            Outcome::SsoExpired { profile } => {
                (sh.sink)(TunnelEvent::SsoExpired {
                    profile: profile.clone(),
                });
                return sh.set(
                    &preset,
                    TunnelStatus::Failed {
                        kind: "SsoExpired".into(),
                        detail: profile,
                    },
                );
            }
            Outcome::Fatal { kind, detail } => return sh.set(&preset, TunnelStatus::Failed { kind, detail }),
            Outcome::Retry(detail) => detail,
        };
        if !preset.auto_reconnect {
            return sh.set(
                &preset,
                TunnelStatus::Failed {
                    kind: "Exited".into(),
                    detail,
                },
            );
        }
        attempt += 1;
        let delay = backoff(attempt, (sh.config.jitter)());
        sh.set(
            &preset,
            TunnelStatus::Reconnecting {
                attempt,
                next_in_secs: delay.as_secs_f64().round() as u32,
            },
        );
        tokio::select! {
            _ = tokio::time::sleep(delay) => {}
            c = ctl.recv() => match c {
                Some(Ctl::Probe) => {} // network is back: retry now
                Some(Ctl::Stop) | None => return sh.set(&preset, TunnelStatus::Stopped),
            },
        }
    }
}

async fn kill<C: TunnelChild>(child: &Arc<C>) {
    let c = child.clone();
    let _ = tokio::task::spawn_blocking(move || c.kill()).await;
}

/// One probe of the local listener (only after a network change, never on a timer).
async fn probe(port: u16) -> bool {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    tokio::task::spawn_blocking(move || TcpStream::connect_timeout(&addr, Duration::from_secs(2)).is_ok())
        .await
        .unwrap_or(false)
}

async fn watch<S: Spawner>(
    sh: &Shared<S>,
    preset: &TunnelPreset,
    sp: Spawned<S::Child>,
    ctl: &mut mpsc::UnboundedReceiver<Ctl>,
) -> Watch {
    let Spawned {
        child,
        mut stderr,
        profile,
    } = sp;
    let child = Arc::new(child);
    let id = preset.id.clone();
    (sh.sink)(TunnelEvent::Pid {
        id: id.clone(),
        pid: Some((child.pid(), child.name())),
    });
    let started = tokio::time::Instant::now();
    let mut up = false;
    let mut lines: Vec<String> = Vec::new();
    let mut tick = tokio::time::interval(sh.config.poll);
    let result = loop {
        tokio::select! {
            Some(l) = stderr.recv() => {
                lines.push(l);
                if lines.len() > 20 {
                    lines.remove(0);
                }
            }
            _ = tick.tick() => {
                if let Some(success) = child.exited() {
                    // Collect what the child wrote before it died.
                    while let Ok(Some(l)) = tokio::time::timeout(Duration::from_secs(1), stderr.recv()).await {
                        lines.push(l);
                    }
                    kill(&child).await; // reap grandchildren
                    let outcome = classify(preset.method, &lines, success, profile.as_deref());
                    break Watch::Ended { outcome, was_up: up };
                }
                if !up && (!port_free(preset.local_port) || started.elapsed() >= sh.config.up_after) {
                    up = true;
                    sh.set(preset, TunnelStatus::Up { since_unix: now_unix() });
                }
            }
            c = ctl.recv() => match c {
                Some(Ctl::Probe) => {
                    if up && !probe(preset.local_port).await {
                        kill(&child).await;
                        break Watch::Ended { outcome: Outcome::Retry("probe failed".into()), was_up: true };
                    }
                }
                Some(Ctl::Stop) | None => {
                    kill(&child).await;
                    break Watch::Stopped;
                }
            },
        }
    };
    (sh.sink)(TunnelEvent::Pid { id, pid: None });
    result
}
