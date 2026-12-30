use super::*;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// A fake child: "exits" when the test (or `kill`) says so.
#[derive(Clone)]
struct FakeChild {
    pid: u32,
    exit: Arc<Mutex<Option<bool>>>,
    killed: Arc<AtomicBool>,
}

impl TunnelChild for FakeChild {
    fn pid(&self) -> u32 {
        self.pid
    }
    fn name(&self) -> String {
        "fake".into()
    }
    fn exited(&self) -> Option<bool> {
        *lock(&self.exit)
    }
    fn kill(&self) {
        self.killed.store(true, Ordering::SeqCst);
        lock(&self.exit).get_or_insert(false);
    }
}

/// One scripted run: stderr lines, then exit with `success` (or stay up when `None`).
struct Script {
    lines: Vec<&'static str>,
    exit: Option<bool>,
}

#[derive(Default)]
struct FakeSpawner {
    scripts: Mutex<VecDeque<Result<Script, Outcome>>>,
    spawned: Mutex<Vec<FakeChild>>,
    port_owner: Mutex<Option<PortOwner>>,
    /// pid -> command name of "live" processes.
    procs: Mutex<HashMap<u32, String>>,
    killed_pids: Mutex<Vec<u32>>,
    next_pid: AtomicU32,
    /// `spawn` never returns, like `StartSession` on a dead network.
    hang: AtomicBool,
}

impl Spawner for Arc<FakeSpawner> {
    type Child = FakeChild;
    async fn spawn(&self, _p: &TunnelPreset) -> Result<Spawned<FakeChild>, Outcome> {
        if self.hang.load(Ordering::SeqCst) {
            std::future::pending::<()>().await;
        }
        let script = lock(&self.scripts).pop_front().unwrap_or(Ok(Script {
            lines: vec![],
            exit: None,
        }))?;
        let (tx, rx) = mpsc::unbounded_channel();
        for l in script.lines {
            tx.send(l.to_owned()).unwrap();
        }
        let child = FakeChild {
            pid: 1000 + self.next_pid.fetch_add(1, Ordering::SeqCst),
            exit: Arc::new(Mutex::new(script.exit)),
            killed: Arc::default(),
        };
        lock(&self.spawned).push(child.clone());
        Ok(Spawned {
            child,
            stderr: rx,
            profile: Some("dev".into()),
        })
    }
    fn port_owner(&self, _port: u16) -> Option<PortOwner> {
        lock(&self.port_owner).clone()
    }
    fn process_name(&self, pid: u32) -> Option<String> {
        lock(&self.procs).get(&pid).cloned()
    }
    fn kill_pid(&self, pid: u32) {
        lock(&self.killed_pids).push(pid);
        lock(&self.procs).remove(&pid);
    }
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn preset(method: TunnelMethod) -> TunnelPreset {
    TunnelPreset {
        id: "t1".into(),
        name: "db".into(),
        via_host_id: match method {
            TunnelMethod::Ssm => "aws:123456789012:us-east-1:i-0123456789abcdef0".into(),
            TunnelMethod::Ssh => "ssh:bastion".into(),
        },
        method,
        local_port: free_port(),
        remote_host: Some("db.internal".into()),
        remote_port: 5432,
        auto_reconnect: true,
        start_on_launch: false,
    }
}

type Events = Arc<Mutex<Vec<TunnelEvent>>>;

fn supervisor(fake: &Arc<FakeSpawner>) -> (Supervisor<Arc<FakeSpawner>>, Events) {
    let events: Events = Arc::default();
    let ev = events.clone();
    let config = Config {
        poll: Duration::from_millis(10),
        up_after: Duration::from_millis(30),
        jitter: Arc::new(|| 0.5), // deterministic: exactly 1, 2, 4 … s
    };
    let sink: Sink = Arc::new(move |e| lock(&ev).push(e));
    (
        Supervisor::new(fake.clone(), Handle::current(), config, sink),
        events,
    )
}

fn statuses(events: &Events) -> Vec<TunnelStatus> {
    lock(events)
        .iter()
        .filter_map(|e| match e {
            TunnelEvent::Status { status, .. } => Some(status.clone()),
            _ => None,
        })
        .collect()
}

/// Waits (paused clock auto-advances) until `f` holds.
async fn until(f: impl Fn() -> bool) {
    for _ in 0..10_000 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("condition not reached");
}

#[test]
fn backoff_schedule() {
    let secs: Vec<u64> = (1..=9).map(|a| backoff(a, 0.5).as_secs()).collect();
    assert_eq!(secs, [1, 2, 4, 8, 16, 32, 60, 60, 60]);
    assert_eq!(backoff(1, 0.0), Duration::from_millis(750));
    assert_eq!(backoff(3, 0.999_999).as_secs_f64().round(), 5.0);
    assert_eq!(backoff(20, 1.0), Duration::from_secs(60), "never above 60 s");
}

#[test]
fn classify_lines() {
    let l = |s: &[&str]| s.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    use TunnelMethod::*;
    assert_eq!(
        classify(
            Ssm,
            &l(&["An error occurred (ExpiredTokenException) when calling StartSession"]),
            false,
            Some("dev")
        ),
        Outcome::SsoExpired {
            profile: "dev".into()
        }
    );
    assert_eq!(
        classify(Ssm, &l(&["Session idle timeout reached"]), false, None),
        Outcome::NormalEnd
    );
    assert_eq!(classify(Ssm, &[], true, None), Outcome::NormalEnd);
    assert!(matches!(
        classify(Ssh, &l(&["bind [127.0.0.1]:5433: Address already in use"]), false, None),
        Outcome::Fatal { kind, .. } if kind == "PortInUse"
    ));
    assert!(matches!(
        classify(Ssh, &l(&["user@h: Permission denied (publickey)."]), false, None),
        Outcome::Fatal { kind, .. } if kind == "Auth"
    ));
    assert!(matches!(
        classify(Ssh, &l(&["Timeout, server h not responding."]), false, None),
        Outcome::Retry(_)
    ));
}

#[test]
fn args_and_document() {
    let mut p = preset(TunnelMethod::Ssh);
    p.local_port = 5433;
    assert_eq!(
        ssh_forward_args(&p).unwrap().last().unwrap(),
        "127.0.0.1:5433:db.internal:5432"
    );
    p.remote_host = None;
    assert!(
        ssh_forward_args(&p)
            .unwrap()
            .contains(&"ExitOnForwardFailure=yes".to_owned())
    );
    assert_eq!(
        ssh_forward_args(&p).unwrap().last().unwrap(),
        "127.0.0.1:5433:localhost:5432"
    );
    p.remote_host = Some("-oProxyCommand=x".into());
    assert!(ssh_forward_args(&p).is_err());
    p.remote_host = Some("a b".into());
    assert!(check_preset(&p).is_err());

    let mut p = preset(TunnelMethod::Ssm);
    p.local_port = 5433;
    let d = ssm_document(&p).unwrap();
    assert_eq!(d.name, "AWS-StartPortForwardingSessionToRemoteHost");
    assert!(d.parameters.contains(&("host".into(), "db.internal".into())));
    p.remote_host = None;
    assert_eq!(ssm_document(&p).unwrap().name, "AWS-StartPortForwardingSession");
    p.via_host_id = "ssh:bastion".into();
    assert!(check_preset(&p).is_err(), "SSM needs an EC2 host");
}

#[test]
fn uuid_shape() {
    let id = new_id();
    assert!(crate::validate::host_id(&format!("manual:{id}")).is_ok(), "{id}");
    assert_eq!(&id[14..15], "4");
    assert_ne!(new_id(), id);
}

#[tokio::test(start_paused = true)]
async fn stop_works_while_spawn_hangs() {
    let fake = Arc::new(FakeSpawner::default());
    fake.hang.store(true, Ordering::SeqCst);
    let (sup, _) = supervisor(&fake);
    sup.start(preset(TunnelMethod::Ssm)).unwrap();
    tokio::task::yield_now().await; // the task is now inside `spawn`
    sup.network_changed(); // must not end the attempt
    tokio::task::yield_now().await;
    assert_eq!(sup.status("t1"), TunnelStatus::Starting);
    tokio::time::timeout(Duration::from_secs(1), sup.stop("t1"))
        .await
        .expect("stop must not wait for spawn");
    assert_eq!(sup.status("t1"), TunnelStatus::Stopped);
    assert!(lock(&fake.spawned).is_empty());
}

#[tokio::test(start_paused = true)]
async fn normal_session_end_reconnects_silently() {
    // Idle timeout (a stderr line) and a clean exit (max duration) both reconnect without backoff.
    let fake = Arc::new(FakeSpawner::default());
    lock(&fake.scripts).extend([
        Ok(Script {
            lines: vec!["Session idle timeout reached"],
            exit: None,
        }),
        Ok(Script {
            lines: vec![],
            exit: None,
        }),
    ]);
    let (sup, events) = supervisor(&fake);
    sup.start(preset(TunnelMethod::Ssm)).unwrap();
    for n in 1..=2 {
        until(|| matches!(sup.status("t1"), TunnelStatus::Up { .. })).await;
        let child = lock(&fake.spawned)[n - 1].clone();
        *lock(&child.exit) = Some(n == 2);
        until(|| lock(&fake.spawned).len() == n + 1).await;
    }
    until(|| matches!(sup.status("t1"), TunnelStatus::Up { .. })).await;
    let st = statuses(&events);
    assert!(
        !st.iter()
            .any(|s| matches!(s, TunnelStatus::Reconnecting { .. } | TunnelStatus::Failed { .. })),
        "{st:?}"
    );
    sup.stop_all().await;
}

#[tokio::test(start_paused = true)]
async fn failures_back_off_then_recover() {
    let fake = Arc::new(FakeSpawner::default());
    for _ in 0..3 {
        lock(&fake.scripts).push_back(Ok(Script {
            lines: vec!["Connection closed by remote host"],
            exit: Some(false),
        }));
    }
    let (sup, events) = supervisor(&fake);
    sup.start(preset(TunnelMethod::Ssh)).unwrap();
    until(|| lock(&fake.spawned).len() == 4).await;
    until(|| matches!(sup.status("t1"), TunnelStatus::Up { .. })).await;
    let waits: Vec<(u32, u32)> = statuses(&events)
        .into_iter()
        .filter_map(|s| match s {
            TunnelStatus::Reconnecting {
                attempt,
                next_in_secs,
            } => Some((attempt, next_in_secs)),
            _ => None,
        })
        .collect();
    assert_eq!(waits, [(1, 1), (2, 2), (3, 4)]);
    sup.stop_all().await;
}

#[tokio::test(start_paused = true)]
async fn credential_failure_stops_retrying() {
    let fake = Arc::new(FakeSpawner::default());
    lock(&fake.scripts).push_back(Ok(Script {
        lines: vec!["An error occurred (ExpiredTokenException): The security token included in the request is expired"],
        exit: Some(false),
    }));
    let (sup, events) = supervisor(&fake);
    sup.start(preset(TunnelMethod::Ssm)).unwrap();
    until(|| matches!(sup.status("t1"), TunnelStatus::Failed { .. })).await;
    tokio::time::sleep(Duration::from_secs(120)).await;
    assert_eq!(lock(&fake.spawned).len(), 1, "no retry");
    assert_eq!(
        sup.status("t1"),
        TunnelStatus::Failed {
            kind: "SsoExpired".into(),
            detail: "dev".into()
        }
    );
    assert!(lock(&events).contains(&TunnelEvent::SsoExpired {
        profile: "dev".into()
    }));

    // StartSession itself failing with expired credentials behaves the same.
    let fake = Arc::new(FakeSpawner::default());
    lock(&fake.scripts).push_back(Err(CoreError::SsoExpired { profile: "p".into() }.into()));
    let (sup, _events) = supervisor(&fake);
    sup.start(preset(TunnelMethod::Ssm)).unwrap();
    until(|| matches!(sup.status("t1"), TunnelStatus::Failed { .. })).await;
    assert!(matches!(sup.status("t1"), TunnelStatus::Failed { kind, .. } if kind == "SsoExpired"));
}

#[tokio::test(start_paused = true)]
async fn port_conflict_fails_before_spawn() {
    let fake = Arc::new(FakeSpawner::default());
    let (sup, _events) = supervisor(&fake);
    let busy = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut p = preset(TunnelMethod::Ssh);
    p.local_port = busy.local_addr().unwrap().port();
    let err = sup.start(p.clone()).unwrap_err();
    assert_eq!(err.port, p.local_port);
    assert!(lock(&fake.spawned).is_empty());

    *lock(&fake.port_owner) = Some(PortOwner {
        pid: 9,
        name: "postgres".into(),
    });
    p.local_port = free_port();
    let err = sup.start(p).unwrap_err();
    assert_eq!(
        err.by,
        PortOwner {
            pid: 9,
            name: "postgres".into()
        }
    );
    assert_eq!(
        sup.status("t1"),
        TunnelStatus::Failed {
            kind: "PortInUse".into(),
            detail: "postgres".into()
        }
    );
}

#[tokio::test(start_paused = true)]
async fn network_change_retries_now_and_probes_once() {
    let fake = Arc::new(FakeSpawner::default());
    lock(&fake.scripts).push_back(Ok(Script {
        lines: vec!["Network is unreachable"],
        exit: Some(false),
    }));
    let (sup, _events) = supervisor(&fake);
    sup.start(preset(TunnelMethod::Ssh)).unwrap();
    until(|| matches!(sup.status("t1"), TunnelStatus::Reconnecting { .. })).await;
    // Simulate a long backoff: without the event the next spawn would wait.
    sup.network_changed();
    until(|| lock(&fake.spawned).len() == 2).await;
    until(|| matches!(sup.status("t1"), TunnelStatus::Up { .. })).await;
    // Up (by time) but nothing listens on the port: the one probe fails and the child is replaced.
    sup.network_changed();
    until(|| lock(&fake.spawned).len() == 3).await;
    assert!(lock(&fake.spawned)[1].killed.load(Ordering::SeqCst));
    sup.stop_all().await;
}

#[tokio::test(start_paused = true)]
async fn clean_shutdown_kills_children_and_clears_pids() {
    let fake = Arc::new(FakeSpawner::default());
    let (sup, events) = supervisor(&fake);
    let mut a = preset(TunnelMethod::Ssh);
    let mut b = preset(TunnelMethod::Ssh);
    a.id = "a".into();
    b.id = "b".into();
    sup.start(a).unwrap();
    sup.start(b).unwrap();
    until(|| lock(&fake.spawned).len() == 2).await;
    sup.stop_all().await;
    assert!(
        lock(&fake.spawned)
            .iter()
            .all(|c| c.killed.load(Ordering::SeqCst))
    );
    assert_eq!(sup.status("a"), TunnelStatus::Stopped);
    assert_eq!(sup.status("b"), TunnelStatus::Stopped);
    let pids = lock(&events)
        .iter()
        .filter(|e| matches!(e, TunnelEvent::Pid { pid: None, .. }))
        .count();
    assert_eq!(pids, 2, "every pid row is cleared");
    assert!(sup.running_ids().is_empty());
}

#[test]
fn orphan_cleanup_matches_pid_and_name() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let fake = Arc::new(FakeSpawner::default());
    let row = |id: &str, pid, name: &str, owner| crate::store::TunnelPid {
        preset_id: id.into(),
        pid,
        name: name.into(),
        owner_pid: owner,
    };
    store.set_tunnel_pid(&row("match", 10, "ssh", 1)).unwrap();
    store.set_tunnel_pid(&row("reused", 11, "ssh", 1)).unwrap();
    store.set_tunnel_pid(&row("gone", 12, "ssh", 1)).unwrap();
    store.set_tunnel_pid(&row("owned", 13, "ssh", 2)).unwrap();
    lock(&fake.procs).extend([
        (10, "ssh".to_owned()),
        (11, "postgres".to_owned()), // PID reused by another program
        (13, "ssh".to_owned()),
        (2, "Ferry".to_owned()), // owner of "owned" still runs
    ]);
    let mut orphaned = kill_orphans(&store, &fake).unwrap();
    orphaned.sort();
    assert_eq!(*lock(&fake.killed_pids), [10]);
    assert_eq!(orphaned, ["gone", "match", "reused"]);
    let left: Vec<String> = store
        .tunnel_pids()
        .unwrap()
        .into_iter()
        .map(|r| r.preset_id)
        .collect();
    assert_eq!(left, ["owned"]);
}
