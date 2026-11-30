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
        }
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
