//! Owns the sing-box process: connect, disconnect, supervision with
//! auto-reconnect, and the in-memory log buffer served to the GUI.

use std::collections::VecDeque;
use std::net::IpAddr;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{anyhow, bail, Context, Result};
use nix::sys::signal::{kill, Signal};
use nix::unistd::Pid;
use rand::Rng;
use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};
use tokio::net::lookup_host;
use tokio::process::Command;
use tokio::sync::{oneshot, watch, Mutex};
use v2t_core::ipc::{ClashApi, FlowTraffic, LogLine, State, Status, TrafficPolicy, TrafficReport};
use v2t_core::{build_config, BuildOptions, Profile, Settings, TUN_INTERFACE};

use crate::{freeze, killswitch, traffic};

const LOG_CAPACITY: usize = 2000;
const START_TIMEOUT: Duration = Duration::from_secs(20);
const STOP_TIMEOUT: Duration = Duration::from_secs(5);
const RECONNECT_ATTEMPTS: u32 = 5;
const RECONNECT_DELAY: Duration = Duration::from_secs(3);

type BoxFuture = std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>>;

pub struct Paths {
    pub sing_box: PathBuf,
    pub state_dir: PathBuf,
}

/// Everything needed to (re)start the same connection.
#[derive(Clone)]
struct Session {
    profile_id: String,
    profile_name: String,
    config_path: PathBuf,
    kill_switch: bool,
    bypass_lan: bool,
    /// First-hop IPs (server or upstream proxy) whitelisted by the kill switch.
    allowed_ips: Vec<IpAddr>,
    clash_api: ClashApi,
}

struct Running {
    pid: u32,
    exited: watch::Receiver<bool>,
}

struct Inner {
    state: State,
    generation: u64,
    session: Option<Session>,
    running: Option<Running>,
    connected_since: Option<u64>,
    last_error: Option<String>,
    logs: VecDeque<LogLine>,
    next_seq: u64,
    usage: traffic::Usage,
    policy: TrafficPolicy,
    session_up: u64,
    session_down: u64,
    connections: Vec<FlowTraffic>,
    warning: Option<String>,
    frozen: bool,
}

pub struct Tunnel {
    paths: Paths,
    inner: Mutex<Inner>,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            for c in chars.by_ref() {
                if c.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

async fn resolve(host: &str, port: u16) -> Result<IpAddr> {
    if let Ok(ip) = host.parse() {
        return Ok(ip);
    }
    let addrs: Vec<IpAddr> = lookup_host((host, port))
        .await
        .with_context(|| format!("cannot resolve {host}"))?
        .map(|a| a.ip())
        .collect();
    addrs
        .iter()
        .find(|ip| ip.is_ipv4())
        .or(addrs.first())
        .copied()
        .ok_or_else(|| anyhow!("no addresses for {host}"))
}

fn free_local_port() -> Result<u16> {
    Ok(std::net::TcpListener::bind("127.0.0.1:0")?
        .local_addr()?
        .port())
}

impl Tunnel {
    pub fn new(paths: Paths) -> Arc<Self> {
        let usage = traffic::load_usage(&paths.state_dir.join("usage.json"));
        Arc::new(Self {
            paths,
            inner: Mutex::new(Inner {
                state: State::Disconnected,
                generation: 0,
                session: None,
                running: None,
                connected_since: None,
                last_error: None,
                logs: VecDeque::new(),
                next_seq: 1,
                usage,
                policy: TrafficPolicy::default(),
                session_up: 0,
                session_down: 0,
                connections: Vec::new(),
                warning: None,
                frozen: false,
            }),
        })
    }

    pub async fn status(&self) -> Status {
        let inner = self.inner.lock().await;
        let session = inner.session.as_ref();
        Status {
            state: inner.state,
            profile_id: session.map(|s| s.profile_id.clone()),
            profile_name: session.map(|s| s.profile_name.clone()),
            connected_since: inner.connected_since,
            last_error: inner.last_error.clone(),
            clash_api: (inner.state == State::Connected)
                .then(|| session.map(|s| s.clash_api.clone()))
                .flatten(),
            frozen: inner.frozen,
        }
    }

    pub async fn traffic_report(&self) -> TrafficReport {
        let inner = self.inner.lock().await;
        TrafficReport {
            session_up: inner.session_up,
            session_down: inner.session_down,
            all_up: inner.usage.all_up,
            all_down: inner.usage.all_down,
            frozen: inner.frozen,
            warning: inner.warning.clone(),
            connections: inner.connections.clone(),
        }
    }

    pub async fn set_policy(&self, policy: TrafficPolicy) {
        let (generation, want) = {
            let mut inner = self.inner.lock().await;
            inner.policy = policy;
            inner.warning = traffic::warnings(&inner.usage, &inner.policy);
            let want = traffic::should_freeze(&inner.usage, &inner.policy)
                && inner.state == State::Connected;
            (inner.generation, want)
        };
        self.sync_freeze(generation, want).await;
    }

    pub async fn reset_traffic(&self) {
        let path = self.paths.state_dir.join("usage.json");
        let (generation, want, usage) = {
            let mut inner = self.inner.lock().await;
            traffic::reset_totals(&mut inner.usage);
            inner.warning = traffic::warnings(&inner.usage, &inner.policy);
            let want = traffic::should_freeze(&inner.usage, &inner.policy)
                && inner.state == State::Connected;
            (inner.generation, want, inner.usage.clone())
        };
        let _ = traffic::save_usage(&path, &usage);
        self.sync_freeze(generation, want).await;
    }

    pub async fn logs_after(&self, after: u64) -> Vec<LogLine> {
        let inner = self.inner.lock().await;
        inner
            .logs
            .iter()
            .filter(|l| l.seq > after)
            .cloned()
            .collect()
    }

    async fn log(&self, text: impl Into<String>) {
        let mut inner = self.inner.lock().await;
        push_log(&mut inner, text.into());
    }

    pub async fn connect(
        self: &Arc<Self>,
        mut profile: Profile,
        mut settings: Settings,
    ) -> Result<()> {
        self.disconnect().await;
        let generation = {
            let mut inner = self.inner.lock().await;
            inner.policy = TrafficPolicy::from_settings(&settings);
            inner.warning = traffic::warnings(&inner.usage, &inner.policy);
            inner.generation += 1;
            inner.state = State::Connecting;
            inner.last_error = None;
            inner.session = None;
            inner.generation
        };

        let result = self
            .prepare_and_start(&mut profile, &mut settings, generation)
            .await;
        let mut inner = self.inner.lock().await;
        if inner.generation != generation {
            bail!("connection was cancelled");
        }
        match result {
            Ok(()) => {
                inner.state = State::Connected;
                inner.connected_since = Some(now());
                inner.warning = traffic::warnings(&inner.usage, &inner.policy);
                let freeze_now = traffic::should_freeze(&inner.usage, &inner.policy);
                push_log(&mut inner, format!("connected to {}", profile.name));
                drop(inner);
                self.spawn_meter(generation);
                self.sync_freeze(generation, freeze_now).await;
                Ok(())
            }
            Err(e) => {
                inner.state = State::Disconnected;
                inner.session = None;
                inner.last_error = Some(format!("{e:#}"));
                Err(e)
            }
        }
    }

    async fn prepare_and_start(
        self: &Arc<Self>,
        profile: &mut Profile,
        settings: &mut Settings,
        generation: u64,
    ) -> Result<()> {
        let server_ip = resolve(&profile.server, profile.port).await?;
        profile.pin_server_ip(server_ip);
        let first_hop = match settings.upstream_proxy.as_mut() {
            Some(up) => {
                let ip = resolve(&up.host, up.port).await?;
                up.host = ip.to_string();
                ip
            }
            None => server_ip,
        };

        let clash_api = ClashApi {
            address: format!("127.0.0.1:{}", free_local_port()?),
            secret: format!("{:032x}", rand::rng().random::<u128>()),
        };
        let config = build_config(
            profile,
            settings,
            &BuildOptions {
                clash_api: Some(clash_api.address.clone()),
                clash_secret: Some(clash_api.secret.clone()),
                log_level: None,
            },
        )?;

        tokio::fs::create_dir_all(&self.paths.state_dir).await?;
        let config_path = self.paths.state_dir.join("config.json");
        write_private(&config_path, &serde_json::to_vec_pretty(&config)?).await?;

        let session = Session {
            profile_id: profile.id.clone(),
            profile_name: profile.name.clone(),
            config_path,
            kill_switch: settings.kill_switch,
            bypass_lan: settings.bypass_lan,
            allowed_ips: vec![first_hop],
            clash_api,
        };
        self.inner.lock().await.session = Some(session.clone());
        self.start_process(&session, generation).await
    }

    /// Spawns sing-box and waits until it reports that it started.
    async fn start_process(self: &Arc<Self>, session: &Session, generation: u64) -> Result<()> {
        {
            // This process's counters start at zero. Forgetting the previous
            // sample here means the next poll adds the whole new session.
            let mut inner = self.inner.lock().await;
            if inner.generation != generation {
                bail!("connection was cancelled");
            }
            inner.usage.sampled_up = 0;
            inner.usage.sampled_down = 0;
        }
        let mut child = Command::new(&self.paths.sing_box)
            .arg("run")
            .arg("-c")
            .arg(&session.config_path)
            .arg("-D")
            .arg(&self.paths.state_dir)
            .arg("--disable-color")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .with_context(|| format!("cannot start {}", self.paths.sing_box.display()))?;

        let pid = child
            .id()
            .ok_or_else(|| anyhow!("sing-box exited immediately"))?;
        let (exited_tx, exited_rx) = watch::channel(false);
        let (ready_tx, ready_rx) = oneshot::channel();
        let ready_tx = Arc::new(std::sync::Mutex::new(Some(ready_tx)));

        self.spawn_reader(child.stdout.take().unwrap(), ready_tx.clone());
        self.spawn_reader(child.stderr.take().unwrap(), ready_tx);

        {
            let mut inner = self.inner.lock().await;
            inner.running = Some(Running {
                pid,
                exited: exited_rx.clone(),
            });
        }

        let this = self.clone();
        tokio::spawn(async move {
            let status = child.wait().await;
            let _ = exited_tx.send(true);
            this.on_exit(
                generation,
                pid,
                status.map(|s| s.to_string()).unwrap_or_default(),
            )
            .await;
        });

        let mut exited = exited_rx;
        let ready = tokio::select! {
            ready = ready_rx => ready.is_ok(),
            _ = exited.wait_for(|e| *e) => false,
            _ = tokio::time::sleep(START_TIMEOUT) => {
                let _ = kill(Pid::from_raw(pid as i32), Signal::SIGTERM);
                bail!("sing-box did not start within {}s", START_TIMEOUT.as_secs())
            }
        };
        if ready {
            return Ok(());
        }
        // Output closed or process exited: wait for it so the tail of the log is complete.
        let _ = exited.wait_for(|e| *e).await;
        let inner = self.inner.lock().await;
        let tail: Vec<&str> = inner
            .logs
            .iter()
            .rev()
            .filter(|l| !l.text.starts_with("sing-box exited"))
            .take(3)
            .map(|l| l.text.as_str())
            .collect();
        bail!(
            "sing-box exited during startup: {}",
            tail.into_iter().rev().collect::<Vec<_>>().join(" | ")
        )
    }

    fn spawn_reader(
        self: &Arc<Self>,
        stream: impl AsyncRead + Unpin + Send + 'static,
        ready: Arc<std::sync::Mutex<Option<oneshot::Sender<()>>>>,
    ) {
        let this = self.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stream).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let line = strip_ansi(&line);
                if line.contains("sing-box started") {
                    if let Some(tx) = ready.lock().unwrap().take() {
                        let _ = tx.send(());
                    }
                }
                this.log(line).await;
            }
        });
    }

    async fn on_exit(self: &Arc<Self>, generation: u64, pid: u32, status: String) {
        let session = {
            let mut inner = self.inner.lock().await;
            if inner.running.as_ref().is_some_and(|r| r.pid == pid) {
                inner.running = None;
            }
            push_log(&mut inner, format!("sing-box exited ({status})"));
            // Stale generation means a user disconnect/reconnect; a non-Connected
            // state means startup failed and `connect` reports it.
            if inner.generation != generation || inner.state != State::Connected {
                return;
            }
            let session = inner.session.clone();
            inner.last_error = Some(format!("tunnel dropped ({status}), reconnecting"));
            inner.connected_since = None;
            inner.state = match &session {
                Some(s) if s.kill_switch => State::Blocked,
                _ => State::Connecting,
            };
            session
        };
        let Some(session) = session else { return };

        if session.kill_switch {
            match killswitch::enable(&session.allowed_ips, session.bypass_lan, TUN_INTERFACE).await
            {
                Ok(()) => self.log("kill switch engaged: traffic blocked").await,
                Err(e) => self.log(format!("kill switch failed: {e:#}")).await,
            }
        }

        tokio::spawn(self.clone().reconnect(session, generation));
    }

    /// Boxed to break the start -> exit -> reconnect -> start future type cycle.
    fn reconnect(self: Arc<Self>, session: Session, generation: u64) -> BoxFuture {
        Box::pin(self.reconnect_loop(session, generation))
    }

    async fn reconnect_loop(self: Arc<Self>, session: Session, generation: u64) {
        for attempt in 1..=RECONNECT_ATTEMPTS {
            tokio::time::sleep(RECONNECT_DELAY).await;
            if self.inner.lock().await.generation != generation {
                return;
            }
            self.log(format!("reconnect attempt {attempt}/{RECONNECT_ATTEMPTS}"))
                .await;
            if self.start_process(&session, generation).await.is_ok() {
                let mut inner = self.inner.lock().await;
                if inner.generation != generation {
                    return;
                }
                inner.state = State::Connected;
                inner.connected_since = Some(now());
                inner.last_error = None;
                push_log(&mut inner, "reconnected".to_string());
                drop(inner);
                killswitch::disable().await;
                return;
            }
        }

        let mut inner = self.inner.lock().await;
        if inner.generation != generation {
            return;
        }
        inner.last_error = Some("tunnel dropped and could not reconnect".into());
        if session.kill_switch {
            push_log(
                &mut inner,
                "giving up; traffic stays blocked until you disconnect".to_string(),
            );
        } else {
            inner.state = State::Disconnected;
            inner.session = None;
        }
    }

    /// Stops sing-box (if running), removes the kill switch and resets state.
    pub async fn disconnect(&self) {
        let running = {
            let mut inner = self.inner.lock().await;
            inner.generation += 1;
            inner.state = State::Disconnected;
            inner.session = None;
            inner.connected_since = None;
            inner.last_error = None;
            inner.session_up = 0;
            inner.session_down = 0;
            inner.connections.clear();
            inner.frozen = false;
            inner.warning = traffic::warnings(&inner.usage, &inner.policy);
            inner.running.take()
        };
        if let Some(mut running) = running {
            let pid = Pid::from_raw(running.pid as i32);
            let _ = kill(pid, Signal::SIGTERM);
            let graceful = tokio::time::timeout(STOP_TIMEOUT, running.exited.wait_for(|e| *e))
                .await
                .is_ok();
            if !graceful {
                let _ = kill(pid, Signal::SIGKILL);
                let _ = running.exited.wait_for(|e| *e).await;
            }
        }
        killswitch::disable().await;
        freeze::disable().await;
    }

    fn spawn_meter(self: &Arc<Self>, generation: u64) {
        let this = self.clone();
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(Duration::from_secs(1));
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                ticker.tick().await;
                let api = {
                    let inner = this.inner.lock().await;
                    if inner.generation != generation {
                        return;
                    }
                    if inner.state != State::Connected {
                        None
                    } else {
                        inner
                            .session
                            .as_ref()
                            .map(|session| session.clash_api.clone())
                    }
                };
                let Some(api) = api else { continue };
                let fetched =
                    tokio::task::spawn_blocking(move || traffic::fetch_snapshot(&api)).await;
                let Ok(Ok(snapshot)) = fetched else { continue };
                this.ingest(generation, snapshot).await;
            }
        });
    }

    async fn ingest(&self, generation: u64, snapshot: traffic::Snapshot) {
        let path = self.paths.state_dir.join("usage.json");
        let (want, usage) = {
            let mut inner = self.inner.lock().await;
            // Skip samples while reconnecting so a late read of the old process
            // cannot be added twice. `sampled_*` was cleared for the new process.
            if inner.generation != generation || inner.state != State::Connected {
                return;
            }
            traffic::apply_sample(&mut inner.usage, snapshot.session_up, snapshot.session_down);
            inner.session_up = snapshot.session_up;
            inner.session_down = snapshot.session_down;
            inner.connections = snapshot.connections;
            inner.warning = traffic::warnings(&inner.usage, &inner.policy);
            let want = traffic::should_freeze(&inner.usage, &inner.policy)
                && inner.state == State::Connected;
            (want, inner.usage.clone())
        };
        let _ = traffic::save_usage(&path, &usage);
        self.sync_freeze(generation, want).await;
    }

    /// Install or remove the freeze table. A disconnect that wins the race
    /// clears the table again so a late sample cannot leave the machine frozen.
    async fn sync_freeze(&self, generation: u64, want: bool) {
        let was = {
            let inner = self.inner.lock().await;
            if inner.generation != generation {
                return;
            }
            inner.frozen
        };
        if want == was {
            return;
        }
        if want {
            if let Err(e) = freeze::enable(TUN_INTERFACE).await {
                self.log(format!("freeze failed: {e:#}")).await;
                return;
            }
            self.log("traffic limit reached: connection frozen").await;
        } else {
            freeze::disable().await;
            self.log("traffic freeze lifted").await;
        }
        let mut inner = self.inner.lock().await;
        if inner.generation != generation {
            drop(inner);
            if want {
                freeze::disable().await;
            }
            return;
        }
        inner.frozen = want;
    }
}

fn push_log(inner: &mut Inner, text: String) {
    let seq = inner.next_seq;
    inner.next_seq += 1;
    inner.logs.push_back(LogLine { seq, text });
    while inner.logs.len() > LOG_CAPACITY {
        inner.logs.pop_front();
    }
}

async fn write_private(path: &std::path::Path, data: &[u8]) -> Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    let path = path.to_owned();
    let data = data.to_owned();
    tokio::task::spawn_blocking(move || {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&path)?;
        f.write_all(&data)
    })
    .await??;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_ansi_codes() {
        assert_eq!(strip_ansi("\x1b[31mFATAL\x1b[0m boom"), "FATAL boom");
    }
}
