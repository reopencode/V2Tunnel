//! nftables table that drops all outgoing traffic except loopback, the TUN
//! interface, the first-hop server and (optionally) the LAN. Installed only
//! while the tunnel is down unexpectedly; `strict_route` covers the
//! connected case.

use std::net::IpAddr;
use std::process::Stdio;

use anyhow::{bail, Context, Result};
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

const TABLE: &str = "v2tunnel_ks";

pub fn ruleset(allowed: &[IpAddr], bypass_lan: bool, tun: &str) -> String {
    let v4: Vec<String> = allowed
        .iter()
        .filter(|ip| ip.is_ipv4())
        .map(|ip| ip.to_string())
        .collect();
    let v6: Vec<String> = allowed
        .iter()
        .filter(|ip| ip.is_ipv6())
        .map(|ip| ip.to_string())
        .collect();

    let mut rules = vec![
        "oifname \"lo\" accept".to_string(),
        format!("oifname \"{tun}\" accept"),
        "udp dport { 67, 68 } accept".to_string(),
    ];
    if !v4.is_empty() {
        rules.push(format!("ip daddr {{ {} }} accept", v4.join(", ")));
    }
    if !v6.is_empty() {
        rules.push(format!("ip6 daddr {{ {} }} accept", v6.join(", ")));
    }
    if bypass_lan {
        rules.push(
            "ip daddr { 10.0.0.0/8, 172.16.0.0/12, 192.168.0.0/16, 169.254.0.0/16 } accept".into(),
        );
        rules.push("ip6 daddr { fe80::/10, fc00::/7 } accept".into());
    }

    // `add` + `delete` makes the script idempotent when the table already exists.
    format!(
        "add table inet {TABLE}\ndelete table inet {TABLE}\ntable inet {TABLE} {{\n  chain output {{\n    type filter hook output priority 0; policy drop;\n{}\n  }}\n}}\n",
        rules.iter().map(|r| format!("    {r}")).collect::<Vec<_>>().join("\n")
    )
}

pub async fn enable(allowed: &[IpAddr], bypass_lan: bool, tun: &str) -> Result<()> {
    let script = ruleset(allowed, bypass_lan, tun);
    let mut child = Command::new("nft")
        .args(["-f", "-"])
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("failed to run nft")?;
    child
        .stdin
        .take()
        .unwrap()
        .write_all(script.as_bytes())
        .await?;
    let out = child.wait_with_output().await?;
    if !out.status.success() {
        bail!(
            "nft failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(())
}

pub async fn disable() {
    let _ = Command::new("nft")
        .args(["delete", "table", "inet", TABLE])
        .stderr(Stdio::null())
        .status()
        .await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ruleset_contents() {
        let rs = ruleset(
            &["1.2.3.4".parse().unwrap(), "2001:db8::1".parse().unwrap()],
            true,
            "v2t0",
        );
        assert!(rs.contains("policy drop;"));
        assert!(rs.contains("ip daddr { 1.2.3.4 } accept"));
        assert!(rs.contains("ip6 daddr { 2001:db8::1 } accept"));
        assert!(rs.contains("192.168.0.0/16"));
        assert!(rs.contains("oifname \"v2t0\" accept"));
    }

    #[test]
    fn ruleset_without_lan() {
        let rs = ruleset(&["1.2.3.4".parse().unwrap()], false, "v2t0");
        assert!(!rs.contains("192.168.0.0/16"));
        assert!(!rs.contains("ip6 daddr"));
    }
}
