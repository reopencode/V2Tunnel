//! v2tunneld: privileged helper that runs sing-box in TUN mode on behalf of
//! the unprivileged V2Tunnel GUI. Talks newline-delimited JSON on a Unix socket.

mod killswitch;
mod ping;
mod tunnel;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result};
use nix::unistd::{chown, Group};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::signal::unix::{signal, SignalKind};
use v2t_core::ipc::{socket_path, Request, Response};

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
    let listener = UnixListener::bind(path).with_context(|| format!("binding {}", path.display()))?;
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

async fn handle(tunnel: &Arc<Tunnel>, req: Request) -> Response {
    match req {
        Request::Connect { profile, settings } => match tunnel.connect(*profile, *settings).await {
            Ok(()) => Response::Status(tunnel.status().await),
            Err(e) => Response::Error { message: format!("{e:#}") },
        },
        Request::Disconnect => {
            tunnel.disconnect().await;
            Response::Status(tunnel.status().await)
        }
        Request::Status => Response::Status(tunnel.status().await),
        Request::Logs { after } => Response::Logs { lines: tunnel.logs_after(after).await },
        Request::Ping { targets } => Response::Ping { results: ping::ping_all(targets).await },
    }
}

async fn serve_client(tunnel: Arc<Tunnel>, stream: UnixStream) -> Result<()> {
    let (read, mut write) = stream.into_split();
    let mut reader = BufReader::new(read);
    let mut line = String::new();
    loop {
        line.clear();
        let n = (&mut reader).take(MAX_REQUEST as u64).read_line(&mut line).await?;
        if n == 0 {
            return Ok(());
        }
        let response = match serde_json::from_str::<Request>(line.trim()) {
            Ok(req) => handle(&tunnel, req).await,
            Err(e) => Response::Error { message: format!("bad request: {e}") },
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
    let tunnel = Tunnel::new(Paths {
        sing_box: env_or("V2T_SINGBOX", DEFAULT_SING_BOX).into(),
        state_dir: env_or("V2T_STATE_DIR", DEFAULT_STATE_DIR).into(),
    });

    // A previous crash may have left the kill switch installed.
    killswitch::disable().await;

    let listener = bind_socket(&socket, &group)?;
    eprintln!("v2tunneld listening on {}", socket.display());

    let mut sigterm = signal(SignalKind::terminate())?;
    let mut sigint = signal(SignalKind::interrupt())?;
    loop {
        tokio::select! {
            accepted = listener.accept() => {
                let (stream, _) = accepted?;
                let tunnel = tunnel.clone();
                tokio::spawn(async move {
                    if let Err(e) = serve_client(tunnel, stream).await {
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
