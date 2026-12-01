//! v2tunneld: privileged helper that runs sing-box in TUN mode on behalf of
//! the unprivileged V2Tunnel GUI. Talks newline-delimited JSON on a Unix socket.

mod freeze;
mod killswitch;
mod ping;
mod speedtest;
mod traffic;
mod tunnel;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result};
use nix::unistd::{chown, Group};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::signal::unix::{signal, SignalKind};
use v2t_core::ipc::{socket_path, Request, Response, TrafficPolicy};

use speedtest::Tester;
use tunnel::{Paths, Tunnel};

const DEFAULT_SING_BOX: &str = "/usr/lib/v2tunnel/sing-box";
const DEFAULT_STATE_DIR: &str = "/etc/v2tunnel/run";
const DEFAULT_GROUP: &str = "v2tunnel";
/// Upper bound for a single request line; profiles are tiny.
const MAX_REQUEST: usize = 1 << 20;

fn env_or(key: &str, default: &str) -> String {
    std::env::var(key).unwrap_or_else(|_| default.to_string())
}

fn bind_socket(path: &Path, group: &str) -> Result<UnixListener> {
    if path.exists() {
        std::fs::remove_file(path).with_context(|| format!("removing stale {}", path.display()))?;
    }
    let listener =
        UnixListener::bind(path).with_context(|| format!("binding {}", path.display()))?;
    // glibc may report a missing group as ENOENT instead of an empty result.
    match Group::from_name(group).ok().flatten() {
        Some(g) => {
            chown(path, None, Some(g.gid))?;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o660))?;
        }
        None => {
            eprintln!("group `{group}` not found; socket is accessible to its owner only");
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
        }
    }
    Ok(listener)
}

async fn handle(tunnel: &Arc<Tunnel>, tester: &Tester, req: Request) -> Response {
    match req {
        Request::RealDelay { profiles, settings } => {
            match tester.real_delay(profiles, *settings).await {
                Ok(results) => Response::Tests { results },
                Err(e) => Response::Error {
                    message: format!("{e:#}"),
                },
            }
        }
        Request::SpeedTest { profile, settings } => match tester.speed(*profile, *settings).await {
            Ok(r) => Response::Tests { results: vec![r] },
            Err(e) => Response::Error {
                message: format!("{e:#}"),
            },
        },
        Request::Connect { profile, settings } => match tunnel.connect(*profile, *settings).await {
            Ok(()) => Response::Status(tunnel.status().await),
            Err(e) => Response::Error {
                message: format!("{e:#}"),
            },
        },
        Request::Disconnect => {
            tunnel.disconnect().await;
            Response::Status(tunnel.status().await)
        }
        Request::Status => Response::Status(tunnel.status().await),
        Request::Logs { after } => Response::Logs {
            lines: tunnel.logs_after(after).await,
        },
        Request::Ping { targets } => Response::Ping {
            results: ping::ping_all(targets).await,
        },
        Request::SetTrafficPolicy {
            limit_total,
            limit_up,
            limit_down,
            freeze,
        } => {
            tunnel
                .set_policy(TrafficPolicy {
                    limit_total,
                    limit_up,
                    limit_down,
                    freeze,
                })
                .await;
            Response::Ok
        }
        Request::ResetTraffic => {
            tunnel.reset_traffic().await;
            Response::Ok
        }
        Request::Traffic => Response::Traffic(tunnel.traffic_report().await),
    }
}

async fn serve_client(tunnel: Arc<Tunnel>, tester: Tester, stream: UnixStream) -> Result<()> {
    let (read, mut write) = stream.into_split();
    let mut reader = BufReader::new(read);
    let mut line = String::new();
    loop {
        line.clear();
        let n = (&mut reader)
            .take(MAX_REQUEST as u64)
            .read_line(&mut line)
            .await?;
        if n == 0 {
            return Ok(());
        }
        let response = match serde_json::from_str::<Request>(line.trim()) {
            Ok(req) => handle(&tunnel, &tester, req).await,
            Err(e) => Response::Error {
                message: format!("bad request: {e}"),
            },
        };
        let mut out = serde_json::to_vec(&response)?;
        out.push(b'\n');
        write.write_all(&out).await?;
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    let socket = PathBuf::from(socket_path());
    let group = env_or("V2T_GROUP", DEFAULT_GROUP);
    let tester = Tester {
        sing_box: env_or("V2T_SINGBOX", DEFAULT_SING_BOX).into(),
        state_dir: env_or("V2T_STATE_DIR", DEFAULT_STATE_DIR).into(),
    };
    let tunnel = Tunnel::new(Paths {
        sing_box: tester.sing_box.clone(),
        state_dir: tester.state_dir.clone(),
    });

    // A previous crash may have left the kill switch or a traffic freeze installed.
    killswitch::disable().await;
    freeze::disable().await;

    let listener = bind_socket(&socket, &group)?;
    eprintln!("v2tunneld listening on {}", socket.display());

    let mut sigterm = signal(SignalKind::terminate())?;
    let mut sigint = signal(SignalKind::interrupt())?;
    loop {
        tokio::select! {
            accepted = listener.accept() => {
                let (stream, _) = accepted?;
                let tunnel = tunnel.clone();
                let tester = tester.clone();
                tokio::spawn(async move {
                    if let Err(e) = serve_client(tunnel, tester, stream).await {
                        eprintln!("client error: {e:#}");
                    }
                });
            }
            _ = sigterm.recv() => break,
            _ = sigint.recv() => break,
        }
    }

    eprintln!("shutting down");
    tunnel.disconnect().await;
    let _ = std::fs::remove_file(&socket);
    Ok(())
}
