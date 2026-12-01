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
    /// Replace the traffic caps used by the running daemon. Byte limits, `0` = off.
    SetTrafficPolicy {
        limit_total: u64,
        limit_up: u64,
        limit_down: u64,
        freeze: bool,
    },
    /// Zero the persisted all-time counters. The current sing-box sample is kept
    /// so those bytes are not counted again.
    ResetTraffic,
    /// Latest session, all-time, and per-flow counters.
    Traffic,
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
    Traffic(TrafficReport),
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
    /// Packets on the TUN are dropped because a traffic cap was reached.
    #[serde(default)]
    pub frozen: bool,
}

/// Caps compared against all-time bytes. A limit of `0` is off.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrafficPolicy {
    pub limit_total: u64,
    pub limit_up: u64,
    pub limit_down: u64,
    pub freeze: bool,
}

impl TrafficPolicy {
    pub fn from_settings(settings: &Settings) -> Self {
        const MB: u64 = 1024 * 1024;
        Self {
            limit_total: settings.traffic_limit_total_mb.saturating_mul(MB),
            limit_up: settings.traffic_limit_upload_mb.saturating_mul(MB),
            limit_down: settings.traffic_limit_download_mb.saturating_mul(MB),
            freeze: settings.freeze_on_limit,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlowTraffic {
    pub id: String,
    pub host: String,
    pub network: String,
    pub upload: u64,
    pub download: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrafficReport {
    pub session_up: u64,
    pub session_down: u64,
    pub all_up: u64,
    pub all_down: u64,
    pub frozen: bool,
    pub warning: Option<String>,
    pub connections: Vec<FlowTraffic>,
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
