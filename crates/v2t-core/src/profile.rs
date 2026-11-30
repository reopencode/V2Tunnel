use serde::{Deserialize, Serialize};

/// One importable server ("location" in the UI).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub id: String,
    pub name: String,
    /// Subscription name or URL this profile came from; `None` for manual imports.
    #[serde(default)]
    pub group: Option<String>,
    pub server: String,
    pub port: u16,
    pub protocol: Protocol,
    #[serde(default)]
    pub transport: Transport,
    #[serde(default)]
    pub tls: Option<Tls>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Protocol {
    Vless {
        uuid: String,
        #[serde(default)]
        flow: Option<String>,
    },
    Vmess {
        uuid: String,
        #[serde(default)]
        alter_id: u32,
        #[serde(default = "default_vmess_security")]
        security: String,
    },
    Trojan {
        password: String,
    },
    Shadowsocks {
        method: String,
        password: String,
    },
    Hysteria2 {
        password: String,
        #[serde(default)]
        obfs_password: Option<String>,
    },
}

fn default_vmess_security() -> String {
    "auto".into()
}

impl Protocol {
    pub fn kind(&self) -> &'static str {
        match self {
            Protocol::Vless { .. } => "vless",
            Protocol::Vmess { .. } => "vmess",
            Protocol::Trojan { .. } => "trojan",
            Protocol::Shadowsocks { .. } => "shadowsocks",
            Protocol::Hysteria2 { .. } => "hysteria2",
        }
    }

    /// QUIC-based protocols cannot be tunneled through an HTTP CONNECT proxy.
    pub fn is_udp_based(&self) -> bool {
        matches!(self, Protocol::Hysteria2 { .. })
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Transport {
    #[default]
    Tcp,
    Ws {
        #[serde(default)]
        path: String,
        #[serde(default)]
        host: Option<String>,
    },
    Grpc {
        #[serde(default)]
        service_name: String,
    },
    Http {
        #[serde(default)]
        path: String,
        #[serde(default)]
        host: Vec<String>,
    },
    HttpUpgrade {
        #[serde(default)]
        path: String,
        #[serde(default)]
        host: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Tls {
    #[serde(default)]
    pub server_name: Option<String>,
    #[serde(default)]
    pub insecure: bool,
    #[serde(default)]
    pub alpn: Vec<String>,
    /// uTLS fingerprint such as `chrome`; required for Reality.
    #[serde(default)]
    pub fingerprint: Option<String>,
    #[serde(default)]
    pub reality: Option<Reality>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Reality {
    pub public_key: String,
    #[serde(default)]
    pub short_id: String,
}

impl Profile {
    /// Replace the server address with a pre-resolved IP while keeping the
    /// original hostname wherever the remote side still needs it (SNI, Host
    /// headers). Lets the daemon whitelist exact IPs in the kill switch.
    pub fn pin_server_ip(&mut self, ip: std::net::IpAddr) {
        let original = std::mem::replace(&mut self.server, ip.to_string());
        if original.parse::<std::net::IpAddr>().is_ok() {
            return;
        }
        if let Some(tls) = self.tls.as_mut() {
            tls.server_name.get_or_insert_with(|| original.clone());
        }
        match &mut self.transport {
            Transport::Ws { host, .. } | Transport::HttpUpgrade { host, .. } => {
                host.get_or_insert(original);
            }
            Transport::Http { host, .. } if host.is_empty() => host.push(original),
            _ => {}
        }
    }
}
