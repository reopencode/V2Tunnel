use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Windscribe-style "Proxy Settings": dial the server through this HTTP proxy.
    /// A copy of the selected entry from `saved_proxies`, or `None` for direct.
    pub upstream_proxy: Option<UpstreamProxy>,
    pub saved_proxies: Vec<UpstreamProxy>,
    /// `https://host/path`, `tls://host`, `tcp://host` or a bare IP (plain UDP).
    pub dns_server: String,
    pub bypass_lan: bool,
    pub kill_switch: bool,
    pub start_on_boot: bool,
    pub auto_connect: bool,
    pub last_profile: Option<String>,
    /// Combined upload + download cap in megabytes. `0` means no cap.
    #[serde(default)]
    pub traffic_limit_total_mb: u64,
    /// Upload cap in megabytes. `0` means no cap.
    #[serde(default)]
    pub traffic_limit_upload_mb: u64,
    /// Download cap in megabytes. `0` means no cap.
    #[serde(default)]
    pub traffic_limit_download_mb: u64,
    /// When a cap is reached, drop tunnel traffic instead of only warning.
    #[serde(default)]
    pub freeze_on_limit: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            upstream_proxy: None,
            saved_proxies: Vec::new(),
            dns_server: "https://1.1.1.1/dns-query".into(),
            bypass_lan: true,
            kill_switch: false,
            start_on_boot: false,
            auto_connect: false,
            last_profile: None,
            traffic_limit_total_mb: 0,
            traffic_limit_upload_mb: 0,
            traffic_limit_download_mb: 0,
            freeze_on_limit: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_settings_file_loads_without_traffic_caps() {
        let settings: Settings = serde_json::from_str(
            r#"{
                "upstream_proxy": null,
                "saved_proxies": [],
                "dns_server": "https://1.1.1.1/dns-query",
                "bypass_lan": true,
                "kill_switch": false,
                "start_on_boot": false,
                "auto_connect": false,
                "last_profile": null
            }"#,
        )
        .unwrap();
        assert_eq!(settings.traffic_limit_total_mb, 0);
        assert_eq!(settings.traffic_limit_upload_mb, 0);
        assert_eq!(settings.traffic_limit_download_mb, 0);
        assert!(!settings.freeze_on_limit);
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct UpstreamProxy {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    pub host: String,
    pub port: u16,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub password: Option<String>,
}
