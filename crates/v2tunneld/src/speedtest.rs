//! "Real" server tests: a throwaway sing-box instance (no TUN) exposes one
//! local proxy port per profile, and plain HTTP requests are sent through
//! them. Unlike the TCP ping, this proves the server actually relays traffic.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use rand::Rng;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::process::{Child, Command};
use tokio::sync::Semaphore;
use tokio::task::JoinSet;
use v2t_core::ipc::TestResult;
use v2t_core::{build_test_config, Profile, Settings};

const DELAY_HOST: &str = "www.gstatic.com";
const DELAY_PATH: &str = "/generate_204";
const DELAY_TIMEOUT: Duration = Duration::from_secs(10);
const DELAY_CONCURRENCY: usize = 16;

const SPEED_HOST: &str = "speed.cloudflare.com";
/// Cloudflare refuses (403) requests much larger than this.
const SPEED_PATH: &str = "/__down?bytes=25000000";
const SPEED_DURATION: Duration = Duration::from_secs(10);
const SPEED_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

const STARTUP_TIMEOUT: Duration = Duration::from_secs(8);

#[derive(Clone)]
pub struct Tester {
    pub sing_box: PathBuf,
    pub state_dir: PathBuf,
}

/// A running test instance; the process and its config go away on drop.
struct Instance {
    _child: Child,
    config: PathBuf,
}

impl Drop for Instance {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.config);
    }
}

fn result(id: &str) -> TestResult {
    TestResult {
        id: id.to_string(),
        delay_ms: None,
        mbps: None,
        error: None,
    }
}

fn free_ports(n: usize) -> Result<Vec<u16>> {
    // Hold all listeners until every port is known so none are handed out twice.
    let listeners = (0..n)
        .map(|_| std::net::TcpListener::bind("127.0.0.1:0"))
        .collect::<std::io::Result<Vec<_>>>()?;
    listeners
        .iter()
        .map(|l| Ok(l.local_addr()?.port()))
        .collect()
}

impl Tester {
    /// Starts sing-box with one listener per profile. Returns the instance, the
    /// port for each startable profile, and errors for the rest.
    async fn start(
        &self,
        profiles: &[Profile],
        settings: &Settings,
    ) -> Result<(Option<Instance>, Vec<(String, u16)>, Vec<(String, String)>)> {
        let ports = free_ports(profiles.len())?;
        let entries: Vec<(u16, &Profile)> = ports.iter().copied().zip(profiles.iter()).collect();
        let (config, failed) = build_test_config(&entries, settings)?;
        let usable: Vec<(String, u16)> = entries
            .iter()
            .filter(|(_, p)| !failed.iter().any(|(id, _)| id == &p.id))
            .map(|(port, p)| (p.id.clone(), *port))
            .collect();
        if usable.is_empty() {
            return Ok((None, usable, failed));
        }

        tokio::fs::create_dir_all(&self.state_dir).await?;
        let path = self
            .state_dir
            .join(format!("test-{:016x}.json", rand::rng().random::<u64>()));
        write_private(&path, &serde_json::to_vec(&config)?).await?;

        let mut child = Command::new(&self.sing_box)
            .arg("run")
            .arg("-c")
            .arg(&path)
            .arg("--disable-color")
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .with_context(|| format!("cannot start {}", self.sing_box.display()))?;
        let mut stderr = child.stderr.take().unwrap();
        let instance = Instance {
            _child: child,
            config: path,
        };

        // Ready once the last listener accepts connections.
        let probe = usable.last().unwrap().1;
        let started = Instant::now();
        loop {
            if TcpStream::connect(("127.0.0.1", probe)).await.is_ok() {
                break;
            }
            if started.elapsed() > STARTUP_TIMEOUT {
                let mut err = String::new();
                let _ = tokio::time::timeout(
                    Duration::from_millis(200),
                    stderr.read_to_string(&mut err),
                )
                .await;
                bail!(
                    "test engine did not start: {}",
                    err.lines().last().unwrap_or("timeout")
                );
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        // Keep draining stderr so sing-box never blocks on a full pipe.
        tokio::spawn(async move {
            let mut sink = Vec::new();
            let _ = stderr.read_to_end(&mut sink).await;
        });
        Ok((Some(instance), usable, failed))
    }

    pub async fn real_delay(
        &self,
        profiles: Vec<Profile>,
        settings: Settings,
    ) -> Result<Vec<TestResult>> {
        let (instance, usable, failed) = self.start(&profiles, &settings).await?;
        let mut results: Vec<TestResult> = failed
            .into_iter()
            .map(|(id, e)| TestResult {
                error: Some(e),
                ..result(&id)
            })
            .collect();

        let limit = Arc::new(Semaphore::new(DELAY_CONCURRENCY));
        let mut set = JoinSet::new();
        for (id, port) in usable {
            let limit = limit.clone();
            set.spawn(async move {
                let _permit = limit.acquire().await;
                // One retry: the first attempt sometimes pays for a cold DNS lookup.
                let mut outcome = measure_delay(port).await;
                if outcome.is_err() {
                    outcome = measure_delay(port).await;
                }
                match outcome {
                    Ok(ms) => TestResult {
                        delay_ms: Some(ms),
                        ..result(&id)
                    },
                    Err(e) => TestResult {
                        error: Some(format!("{e:#}")),
                        ..result(&id)
                    },
                }
            });
        }
        while let Some(r) = set.join_next().await {
            if let Ok(r) = r {
                results.push(r);
            }
        }
        drop(instance);
        Ok(results)
    }

    pub async fn speed(&self, profile: Profile, settings: Settings) -> Result<TestResult> {
        let id = profile.id.clone();
        let (instance, usable, failed) = self
            .start(std::slice::from_ref(&profile), &settings)
            .await?;
        if let Some((_, e)) = failed.into_iter().next() {
            return Ok(TestResult {
                error: Some(e),
                ..result(&id)
            });
        }
        let port = usable[0].1;
        let outcome = measure_speed(port).await;
        drop(instance);
        Ok(match outcome {
            Ok((ms, mbps)) => TestResult {
                delay_ms: Some(ms),
                mbps: Some(mbps),
                ..result(&id)
            },
            Err(e) => TestResult {
                error: Some(format!("{e:#}")),
                ..result(&id)
            },
        })
    }
}

/// Sends a GET through the local HTTP proxy port and waits for the response
/// headers. Returns the open stream, any body bytes already read, and the time
/// until the headers arrived.
async fn request(port: u16, host: &str, path: &str) -> Result<(TcpStream, usize, Duration)> {
    let start = Instant::now();
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await?;
    let req = format!(
        "GET http://{host}{path} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: V2Tunnel\r\nAccept: */*\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(req.as_bytes()).await?;

    let mut head = Vec::with_capacity(1024);
    let mut buf = [0u8; 4096];
    loop {
        let n = stream.read(&mut buf).await?;
        if n == 0 {
            bail!("server closed the connection");
        }
        head.extend_from_slice(&buf[..n]);
        if let Some(end) = head.windows(4).position(|w| w == b"\r\n\r\n") {
            let status_line = String::from_utf8_lossy(
                &head[..head.iter().position(|&b| b == b'\r').unwrap_or(0)],
            )
            .to_string();
            let code: u16 = status_line
                .split_whitespace()
                .nth(1)
                .and_then(|c| c.parse().ok())
                .ok_or_else(|| anyhow!("bad response: {status_line}"))?;
            // sing-box answers 502 itself when the outbound can't relay the request.
            if code == 502 {
                bail!("server did not relay traffic (wrong credentials, blocked, or down)");
            }
            if !(200..300).contains(&code) {
                bail!("HTTP {code}");
            }
            return Ok((stream, head.len() - end - 4, start.elapsed()));
        }
        if head.len() > 64 * 1024 {
            bail!("response headers too large");
        }
    }
}

async fn measure_delay(port: u16) -> Result<u32> {
    let (_, _, elapsed) =
        tokio::time::timeout(DELAY_TIMEOUT, request(port, DELAY_HOST, DELAY_PATH))
            .await
            .map_err(|_| anyhow!("timeout"))??;
    Ok(elapsed.as_millis().min(u32::MAX as u128) as u32)
}

async fn measure_speed(port: u16) -> Result<(u32, f64)> {
    let (mut stream, already, ttfb) =
        tokio::time::timeout(SPEED_CONNECT_TIMEOUT, request(port, SPEED_HOST, SPEED_PATH))
            .await
            .map_err(|_| anyhow!("timeout"))??;

    let start = Instant::now();
    let mut total = already as u64;
    let mut buf = vec![0u8; 64 * 1024];
    while start.elapsed() < SPEED_DURATION {
        let remaining = SPEED_DURATION.saturating_sub(start.elapsed());
        match tokio::time::timeout(remaining, stream.read(&mut buf)).await {
            Ok(Ok(0)) | Err(_) => break,
            Ok(Ok(n)) => total += n as u64,
            Ok(Err(e)) => {
                if total == 0 {
                    return Err(e.into());
                }
                break;
            }
        }
    }
    let secs = start.elapsed().as_secs_f64().max(0.001);
    if total == 0 {
        bail!("no data received");
    }
    let mbps = (total as f64 * 8.0 / secs / 1_000_000.0 * 100.0).round() / 100.0;
    Ok((ttfb.as_millis().min(u32::MAX as u128) as u32, mbps))
}

async fn write_private(path: &Path, data: &[u8]) -> Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    let (path, data) = (path.to_owned(), data.to_owned());
    tokio::task::spawn_blocking(move || {
        use std::io::Write;
        std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&path)?
            .write_all(&data)
    })
    .await??;
    Ok(())
}
