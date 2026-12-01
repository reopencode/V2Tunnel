//! TCP handshake latency, measured on the physical uplink so results stay
//! meaningful while the tunnel is up.

use std::net::SocketAddr;
use std::time::{Duration, Instant};

use tokio::net::{lookup_host, TcpSocket};
use tokio::task::JoinSet;
use v2t_core::ipc::{PingResult, PingTarget};
use v2t_core::TUN_INTERFACE;

const TIMEOUT: Duration = Duration::from_secs(3);

/// Interface of the lowest-metric IPv4 default route that isn't our TUN.
pub fn default_interface() -> Option<String> {
    let table = std::fs::read_to_string("/proc/net/route").ok()?;
    table
        .lines()
        .skip(1)
        .filter_map(|line| {
            let cols: Vec<&str> = line.split_whitespace().collect();
            let (iface, dest, mask, metric) =
                (cols.first()?, cols.get(1)?, cols.get(7)?, cols.get(6)?);
            (*dest == "00000000" && *mask == "00000000" && *iface != TUN_INTERFACE)
                .then(|| (metric.parse::<u32>().unwrap_or(u32::MAX), iface.to_string()))
        })
        .min()
        .map(|(_, iface)| iface)
}

async fn ping_one(target: PingTarget, iface: Option<String>) -> PingResult {
    let ms = async {
        let addr: SocketAddr = lookup_host((target.host.as_str(), target.port))
            .await
            .ok()?
            .next()?;
        let socket = if addr.is_ipv4() {
            TcpSocket::new_v4()
        } else {
            TcpSocket::new_v6()
        }
        .ok()?;
        if let Some(iface) = iface.as_ref().filter(|_| !addr.ip().is_loopback()) {
            // Needs CAP_NET_RAW; without it we fall back to the routed path.
            let _ = socket.bind_device(Some(iface.as_bytes()));
        }
        let start = Instant::now();
        tokio::time::timeout(TIMEOUT, socket.connect(addr))
            .await
            .ok()?
            .ok()?;
        Some(start.elapsed().as_millis().min(u32::MAX as u128) as u32)
    }
    .await;
    PingResult { id: target.id, ms }
}

pub async fn ping_all(targets: Vec<PingTarget>) -> Vec<PingResult> {
    let iface = default_interface();
    let mut set = JoinSet::new();
    for t in targets {
        set.spawn(ping_one(t, iface.clone()));
    }
    let mut results = Vec::new();
    while let Some(r) = set.join_next().await {
        if let Ok(r) = r {
            results.push(r);
        }
    }
    results
}
