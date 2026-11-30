//! Newline-delimited JSON protocol on the daemon's Unix socket: the client
//! writes one `Request` per line and reads exactly one `Response` line back.

use serde::{Deserialize, Serialize};

use crate::{Profile, Settings};

pub const SOCKET_PATH: &str = "/run/v2tunnel.sock";
pub const SOCKET_ENV: &str = "V2T_SOCKET";

pub fn socket_path() -> String {
    std::env::var(SOCKET_ENV).unwrap_or_else(|_| SOCKET_PATH.to_string())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Request {
    Connect {
        profile: Box<Profile>,
        settings: Box<Settings>,
    },
    Disconnect,
    Status,
    /// Fetch log lines with sequence number greater than `after`.
    Logs {
        after: u64,
    },
    Ping {
        targets: Vec<PingTarget>,
    },
    /// HTTP request through each server (and the upstream proxy, if set).
    RealDelay {
        profiles: Vec<Profile>,
        settings: Box<Settings>,
    },
    /// Download throughput through one server.
    SpeedTest {
        profile: Box<Profile>,
        settings: Box<Settings>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TestResult {
    pub id: String,
    pub delay_ms: Option<u32>,
    pub mbps: Option<f64>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PingTarget {
    pub id: String,
    pub host: String,
    pub port: u16,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Response {
    Ok,
    Error { message: String },
    Status(Status),
    Logs { lines: Vec<LogLine> },
    Ping { results: Vec<PingResult> },
    Tests { results: Vec<TestResult> },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Disconnected,
    Connecting,
    Connected,
    /// The tunnel died while the kill switch is on; traffic is blocked.
    Blocked,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Status {
    pub state: State,
    pub profile_id: Option<String>,
    pub profile_name: Option<String>,
    /// Unix seconds when the current connection came up.
    pub connected_since: Option<u64>,
    pub last_error: Option<String>,
    /// Clash API endpoint for live traffic stats while connected.
    pub clash_api: Option<ClashApi>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClashApi {
    pub address: String,
    pub secret: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogLine {
    pub seq: u64,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PingResult {
    pub id: String,
    /// Round-trip of a TCP handshake in milliseconds; `None` on failure.
    pub ms: Option<u32>,
}
