//! nftables table that drops packets on the TUN interface while a traffic cap
//! is frozen. sing-box keeps running, so removing the table resumes traffic
//! without a reconnect. The daemon deletes the table on startup and on disconnect.

use std::process::Stdio;

use anyhow::{bail, Context, Result};
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

const TABLE: &str = "v2tunnel_freeze";

pub fn ruleset(tun: &str) -> String {
    format!(
        "\
add table inet {TABLE}
delete table inet {TABLE}
table inet {TABLE} {{
  chain input {{
    type filter hook input priority 0; policy accept;
    iifname \"{tun}\" drop
  }}
  chain output {{
    type filter hook output priority 0; policy accept;
    oifname \"{tun}\" drop
  }}
  chain forward {{
    type filter hook forward priority 0; policy accept;
    iifname \"{tun}\" drop
    oifname \"{tun}\" drop
  }}
}}
"
    )
}

pub async fn enable(tun: &str) -> Result<()> {
    let script = ruleset(tun);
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
    fn ruleset_drops_tun_packets() {
        let rules = ruleset("v2t0");
        assert!(rules.contains("table inet v2tunnel_freeze"));
        assert!(rules.contains("hook input"));
        assert!(rules.contains("hook output"));
        assert!(rules.contains("hook forward"));
        assert!(rules.contains("iifname \"v2t0\" drop"));
        assert!(rules.contains("oifname \"v2t0\" drop"));
    }
}
