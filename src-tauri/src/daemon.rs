//! Client for the v2tunneld Unix socket. One request per connection keeps
//! long-running calls (connect) from blocking quick ones (status).

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use v2t_core::ipc::{socket_path, Request, Response};

pub async fn call(req: &Request) -> Result<Response, String> {
    let path = socket_path();
    let stream = UnixStream::connect(&path).await.map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused => {
            "V2Tunnel service is not running. Start it with: sudo systemctl start v2tunneld".to_string()
        }
        std::io::ErrorKind::PermissionDenied => format!(
            "No permission to talk to the V2Tunnel service ({path}). Add yourself to the `v2tunnel` group and log in again."
        ),
        _ => format!("cannot reach V2Tunnel service: {e}"),
    })?;
    let (read, mut write) = stream.into_split();
    let mut line = serde_json::to_string(req).map_err(|e| e.to_string())?;
    line.push('\n');
    write
        .write_all(line.as_bytes())
        .await
        .map_err(|e| e.to_string())?;

    let mut reply = String::new();
    BufReader::new(read)
        .read_line(&mut reply)
        .await
        .map_err(|e| e.to_string())?;
    let response: Response =
        serde_json::from_str(&reply).map_err(|e| format!("bad daemon reply: {e}"))?;
    match response {
        Response::Error { message } => Err(message),
        other => Ok(other),
    }
}
