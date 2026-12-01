//! All-time byte accounting and Clash API snapshots.
//!
//! sing-box counters reset every time the process starts. `Usage::sampled_*`
//! remembers the last counter already folded into the all-time totals, so a
//! later poll only adds the growth. A counter that goes backwards is a new
//! process: its whole value is new traffic.

use std::path::Path;
use std::time::Duration;

use v2t_core::ipc::{ClashApi, FlowTraffic, TrafficPolicy};

const MAX_FLOWS: usize = 100;

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct Usage {
    pub all_up: u64,
    pub all_down: u64,
    #[serde(default)]
    pub sampled_up: u64,
    #[serde(default)]
    pub sampled_down: u64,
}

#[derive(Debug, Clone)]
pub struct Snapshot {
    pub session_up: u64,
    pub session_down: u64,
    pub connections: Vec<FlowTraffic>,
}

pub fn load_usage(path: &Path) -> Usage {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

pub fn save_usage(path: &Path, usage: &Usage) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let data = serde_json::to_vec_pretty(usage).map_err(std::io::Error::other)?;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)?;
    file.write_all(&data)
}

/// Add only the bytes that appeared since the previous sample.
pub fn apply_sample(usage: &mut Usage, session_up: u64, session_down: u64) {
    usage.all_up += delta(usage.sampled_up, session_up);
    usage.all_down += delta(usage.sampled_down, session_down);
    usage.sampled_up = session_up;
    usage.sampled_down = session_down;
}

/// Forgive the totals. `sampled_*` stays so the current sing-box counters are
/// not added again on the next poll.
pub fn reset_totals(usage: &mut Usage) {
    usage.all_up = 0;
    usage.all_down = 0;
}

pub fn warnings(usage: &Usage, policy: &TrafficPolicy) -> Option<String> {
    let mut parts = Vec::new();
    if over(usage.all_up, policy.limit_up) {
        parts.push(format!(
            "Upload limit reached ({} / {})",
            format_bytes(usage.all_up),
            format_bytes(policy.limit_up)
        ));
    }
    if over(usage.all_down, policy.limit_down) {
        parts.push(format!(
            "Download limit reached ({} / {})",
            format_bytes(usage.all_down),
            format_bytes(policy.limit_down)
        ));
    }
    let total = usage.all_up.saturating_add(usage.all_down);
    if over(total, policy.limit_total) {
        parts.push(format!(
            "Total limit reached ({} / {})",
            format_bytes(total),
            format_bytes(policy.limit_total)
        ));
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join(". "))
    }
}

pub fn should_freeze(usage: &Usage, policy: &TrafficPolicy) -> bool {
    policy.freeze && warnings(usage, policy).is_some()
}

pub fn fetch_snapshot(api: &ClashApi) -> anyhow::Result<Snapshot> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(2)))
        .proxy(None)
        .build()
        .into();
    let value: serde_json::Value = agent
        .get(&format!("http://{}/connections", api.address))
        .header("Authorization", &format!("Bearer {}", api.secret))
        .call()
        .map_err(|e| anyhow::anyhow!("{e}"))?
        .body_mut()
        .read_json()
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    Ok(parse_snapshot(&value))
}

pub fn parse_snapshot(value: &serde_json::Value) -> Snapshot {
    let mut connections = value["connections"]
        .as_array()
        .map(|list| {
            list.iter()
                .enumerate()
                .map(|(index, item)| FlowTraffic {
                    id: item["id"]
                        .as_str()
                        .filter(|id| !id.is_empty())
                        .map(str::to_string)
                        .unwrap_or_else(|| format!("flow-{index}")),
                    host: flow_host(&item["metadata"]),
                    network: item["metadata"]["network"]
                        .as_str()
                        .unwrap_or("")
                        .to_string(),
                    upload: json_u64(&item["upload"]),
                    download: json_u64(&item["download"]),
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    connections.sort_by(|a, b| {
        b.upload
            .saturating_add(b.download)
            .cmp(&a.upload.saturating_add(a.download))
    });
    connections.truncate(MAX_FLOWS);
    Snapshot {
        session_up: json_u64(&value["uploadTotal"]),
        session_down: json_u64(&value["downloadTotal"]),
        connections,
    }
}

fn delta(sampled: u64, current: u64) -> u64 {
    if current >= sampled {
        current - sampled
    } else {
        current
    }
}

fn over(used: u64, limit: u64) -> bool {
    limit > 0 && used >= limit
}

fn json_u64(value: &serde_json::Value) -> u64 {
    value
        .as_u64()
        .or_else(|| value.as_i64().map(|n| n.max(0) as u64))
        .unwrap_or(0)
}

fn flow_host(meta: &serde_json::Value) -> String {
    let host = meta["host"].as_str().unwrap_or("").trim();
    if !host.is_empty() {
        return host.to_string();
    }
    let ip = meta["destinationIP"].as_str().unwrap_or("");
    if ip.is_empty() {
        return "unknown".into();
    }
    match meta["destinationPort"]
        .as_str()
        .filter(|port| !port.is_empty())
    {
        Some(port) => format!("{ip}:{port}"),
        None => ip.to_string(),
    }
}

fn format_bytes(n: u64) -> String {
    const K: u64 = 1024;
    const M: u64 = K * 1024;
    const G: u64 = M * 1024;
    if n >= G {
        format!("{:.2} GB", n as f64 / G as f64)
    } else if n >= M {
        format!("{:.1} MB", n as f64 / M as f64)
    } else if n >= K {
        format!("{:.0} KB", n as f64 / K as f64)
    } else {
        format!("{n} B")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_adds_only_the_growth_and_a_reset_counts_as_new() {
        let mut usage = Usage::default();
        apply_sample(&mut usage, 100, 200);
        assert_eq!(
            (
                usage.all_up,
                usage.all_down,
                usage.sampled_up,
                usage.sampled_down
            ),
            (100, 200, 100, 200)
        );
        apply_sample(&mut usage, 150, 260);
        assert_eq!((usage.all_up, usage.all_down), (150, 260));
        apply_sample(&mut usage, 10, 20);
        assert_eq!(
            (
                usage.all_up,
                usage.all_down,
                usage.sampled_up,
                usage.sampled_down
            ),
            (160, 280, 10, 20)
        );
    }

    #[test]
    fn reset_forgives_totals_without_counting_the_current_sample_again() {
        let mut usage = Usage::default();
        apply_sample(&mut usage, 100, 200);
        reset_totals(&mut usage);
        assert_eq!(
            (
                usage.all_up,
                usage.all_down,
                usage.sampled_up,
                usage.sampled_down
            ),
            (0, 0, 100, 200)
        );
        apply_sample(&mut usage, 110, 250);
        assert_eq!((usage.all_up, usage.all_down), (10, 50));
    }

    #[test]
    fn caps_warn_and_freeze_only_when_asked() {
        let usage = Usage {
            all_up: 150,
            all_down: 50,
            ..Usage::default()
        };
        let open = TrafficPolicy {
            limit_up: 100,
            limit_down: 0,
            limit_total: 0,
            freeze: false,
        };
        assert_eq!(
            warnings(&usage, &open).as_deref(),
            Some("Upload limit reached (150 B / 100 B)")
        );
        assert!(!should_freeze(&usage, &open));

        let freezing = TrafficPolicy {
            freeze: true,
            ..open
        };
        assert!(should_freeze(&usage, &freezing));

        let raised = TrafficPolicy {
            limit_up: 1000,
            freeze: true,
            ..open
        };
        assert_eq!(warnings(&usage, &raised), None);
        assert!(!should_freeze(&usage, &raised));

        let total = TrafficPolicy {
            limit_total: 100,
            limit_up: 0,
            limit_down: 0,
            freeze: true,
        };
        assert_eq!(
            warnings(&usage, &total).as_deref(),
            Some("Total limit reached (200 B / 100 B)")
        );
        assert!(should_freeze(&usage, &total));

        let download = TrafficPolicy {
            limit_down: 40,
            ..TrafficPolicy::default()
        };
        assert_eq!(
            warnings(&usage, &download).as_deref(),
            Some("Download limit reached (50 B / 40 B)")
        );
    }

    #[test]
    fn zero_caps_never_warn() {
        let usage = Usage {
            all_up: 9,
            all_down: 9,
            ..Usage::default()
        };
        assert_eq!(warnings(&usage, &TrafficPolicy::default()), None);
        assert!(!should_freeze(
            &usage,
            &TrafficPolicy {
                freeze: true,
                ..TrafficPolicy::default()
            }
        ));
    }

    #[test]
    fn parse_snapshot_reads_totals_hosts_and_keeps_the_largest_flows() {
        let mut connections = Vec::new();
        for i in 0..101 {
            connections.push(serde_json::json!({
                "id": format!("c{i}"),
                "upload": i,
                "download": i,
                "metadata": { "network": "tcp", "host": "", "destinationIP": "1.2.3.4", "destinationPort": "443" }
            }));
        }
        connections[100]["metadata"]["host"] = serde_json::json!("example.com");
        let value = serde_json::json!({
            "uploadTotal": 10,
            "downloadTotal": 20,
            "connections": connections
        });
        let snapshot = parse_snapshot(&value);
        assert_eq!((snapshot.session_up, snapshot.session_down), (10, 20));
        assert_eq!(snapshot.connections.len(), 100);
        assert_eq!(snapshot.connections[0].id, "c100");
        assert_eq!(snapshot.connections[0].host, "example.com");
        assert_eq!(snapshot.connections[0].network, "tcp");
        assert!(snapshot.connections.iter().all(|flow| flow.id != "c0"));
    }
}
