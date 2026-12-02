//! Generates a sing-box (1.14) configuration that routes the whole system
//! through a TUN interface into the selected profile.

use serde_json::{json, Map, Value};

use crate::profile::{Profile, Protocol, Tls, Transport};
use crate::settings::{Settings, UpstreamProxy};
use crate::{Error, Result};

pub const TUN_INTERFACE: &str = "v2t0";
pub const PROXY_TAG: &str = "proxy";
pub const DIRECT_TAG: &str = "direct";
pub const UPSTREAM_TAG: &str = "upstream";

#[derive(Debug, Clone, Default)]
pub struct BuildOptions {
    /// `host:port` for the Clash API used for live traffic stats.
    pub clash_api: Option<String>,
    pub clash_secret: Option<String>,
    pub log_level: Option<String>,
}

/// Outbound for `profile`, chained through the upstream HTTP proxy when one is set.
fn proxied_outbound(profile: &Profile, settings: &Settings, tag: &str) -> Result<Value> {
    if settings.upstream_proxy.is_some() && profile.protocol.is_udp_based() {
        return Err(Error::Unsupported(format!(
            "{} uses QUIC and cannot be dialed through an HTTP proxy",
            profile.protocol.kind()
        )));
    }
    let mut o = outbound(profile, tag)?;
    if settings.upstream_proxy.is_some() {
        o.insert("detour".into(), json!(UPSTREAM_TAG));
    }
    Ok(Value::Object(o))
}

pub fn build_config(profile: &Profile, settings: &Settings, opts: &BuildOptions) -> Result<Value> {
    let mut outbounds = vec![proxied_outbound(profile, settings, PROXY_TAG)?];
    if let Some(up) = &settings.upstream_proxy {
        outbounds.push(upstream_outbound(up)?);
    }
    outbounds.push(json!({ "type": "direct", "tag": DIRECT_TAG }));

    let mut route_rules = vec![
        json!({ "action": "sniff" }),
        json!({ "protocol": "dns", "action": "hijack-dns" }),
    ];
    if settings.bypass_lan {
        route_rules.push(json!({ "ip_is_private": true, "outbound": DIRECT_TAG }));
    }
    // Chrome opens Google over QUIC. VLESS Vision and several other outbounds
    // cannot carry that UDP, and the failed session shows up as
    // ERR_QUIC_PROTOCOL_ERROR instead of falling back to TCP. Reject it so the
    // browser retries the same navigation over HTTPS. The port rule covers
    // packets sniff does not classify.
    route_rules.push(json!({ "protocol": "quic", "action": "reject" }));
    route_rules.push(json!({ "network": "udp", "port": 443, "action": "reject" }));

    let mut config = json!({
        "log": {
            "level": opts.log_level.as_deref().unwrap_or("info"),
            "timestamp": true
        },
        "dns": {
            "servers": [
                { "type": "local", "tag": "local" },
                remote_dns(&settings.dns_server)?
            ],
            "final": "remote",
            // prefer_ipv4 still answers AAAA. Chrome then connects to Google
            // over IPv6, the egress closes that TLS handshake, and the browser
            // shows ERR_CONNECTION_CLOSED. ipv4_only drops AAAA answers.
            "strategy": "ipv4_only"
        },
        "inbounds": [{
            "type": "tun",
            "tag": "tun-in",
            "interface_name": TUN_INTERFACE,
            // No IPv6 address: with strict_route, sing-box marks IPv6
            // unreachable instead of accepting it and closing it mid-handshake.
            // Cached AAAA results then fail immediately and Chrome uses IPv4.
            "address": ["172.19.0.1/30"],
            "mtu": 9000,
            "auto_route": true,
            "strict_route": true,
            "stack": "mixed"
        }],
        "outbounds": outbounds,
        "route": {
            "rules": route_rules,
            "final": PROXY_TAG,
            "auto_detect_interface": true,
            "default_domain_resolver": "local"
        }
    });

    if let Some(addr) = &opts.clash_api {
        config["experimental"] = json!({
            "clash_api": {
                "external_controller": addr,
                "secret": opts.clash_secret.clone().unwrap_or_default()
            }
        });
    }
    Ok(config)
}

fn is_ip(host: &str) -> bool {
    host.parse::<std::net::IpAddr>().is_ok()
}

fn remote_dns(spec: &str) -> Result<Value> {
    let spec = spec.trim();
    let (kind, rest) = match spec.split_once("://") {
        Some((scheme, rest)) => (scheme.to_ascii_lowercase(), rest),
        None => ("udp".to_string(), spec),
    };
    if !matches!(kind.as_str(), "udp" | "tcp" | "tls" | "https") {
        return Err(Error::InvalidSettings(format!(
            "unsupported DNS scheme `{kind}`"
        )));
    }
    let (authority, path) = match rest.split_once('/') {
        Some((a, p)) => (a, Some(format!("/{p}"))),
        None => (rest, None),
    };
    let (host, port) = split_host_port(authority)?;
    if host.is_empty() {
        return Err(Error::InvalidSettings("empty DNS server".into()));
    }

    let mut server = Map::new();
    server.insert("type".into(), json!(kind));
    server.insert("tag".into(), json!("remote"));
    server.insert("server".into(), json!(host));
    if let Some(port) = port {
        server.insert("server_port".into(), json!(port));
    }
    if kind == "https" {
        if let Some(path) = path.filter(|p| p != "/") {
            server.insert("path".into(), json!(path));
        }
    }
    if !is_ip(&host) {
        server.insert("domain_resolver".into(), json!("local"));
    }
    server.insert("detour".into(), json!(PROXY_TAG));
    Ok(Value::Object(server))
}

fn split_host_port(authority: &str) -> Result<(String, Option<u16>)> {
    if let Some(rest) = authority.strip_prefix('[') {
        let (host, after) = rest
            .split_once(']')
            .ok_or_else(|| Error::InvalidSettings("bad IPv6 DNS address".into()))?;
        let port = after
            .strip_prefix(':')
            .map(|p| {
                p.parse()
                    .map_err(|_| Error::InvalidSettings("bad DNS port".into()))
            })
            .transpose()?;
        return Ok((host.to_string(), port));
    }
    if is_ip(authority) {
        return Ok((authority.to_string(), None));
    }
    match authority.rsplit_once(':') {
        Some((h, p)) => Ok((
            h.to_string(),
            Some(
                p.parse()
                    .map_err(|_| Error::InvalidSettings("bad DNS port".into()))?,
            ),
        )),
        None => Ok((authority.to_string(), None)),
    }
}

fn upstream_outbound(up: &UpstreamProxy) -> Result<Value> {
    if up.host.trim().is_empty() || up.port == 0 {
        return Err(Error::InvalidSettings(
            "proxy host and port are required".into(),
        ));
    }
    let mut o = Map::new();
    o.insert("type".into(), json!("http"));
    o.insert("tag".into(), json!(UPSTREAM_TAG));
    o.insert("server".into(), json!(up.host.trim()));
    o.insert("server_port".into(), json!(up.port));
    if let Some(u) = up.username.as_deref().filter(|s| !s.is_empty()) {
        o.insert("username".into(), json!(u));
        o.insert(
            "password".into(),
            json!(up.password.clone().unwrap_or_default()),
        );
    }
    Ok(Value::Object(o))
}

/// Config for measuring servers without the TUN: each profile gets its own
/// HTTP/SOCKS listener on `127.0.0.1:<port>` routed to that profile's outbound.
/// Profiles that can't be expressed are returned as `(id, error)` instead.
pub fn build_test_config(
    entries: &[(u16, &Profile)],
    settings: &Settings,
) -> Result<(Value, Vec<(String, String)>)> {
    let mut inbounds = Vec::new();
    let mut outbounds = Vec::new();
    let mut rules = Vec::new();
    let mut failed = Vec::new();

    for (i, (port, profile)) in entries.iter().enumerate() {
        let (in_tag, out_tag) = (format!("in-{i}"), format!("out-{i}"));
        match proxied_outbound(profile, settings, &out_tag) {
            Ok(o) => {
                outbounds.push(o);
                inbounds.push(json!({
                    "type": "mixed",
                    "tag": in_tag,
                    "listen": "127.0.0.1",
                    "listen_port": port
                }));
                rules.push(json!({ "inbound": in_tag, "outbound": out_tag }));
            }
            Err(e) => failed.push((profile.id.clone(), e.to_string())),
        }
    }
    if let Some(up) = &settings.upstream_proxy {
        outbounds.push(upstream_outbound(up)?);
    }
    outbounds.push(json!({ "type": "direct", "tag": DIRECT_TAG }));

    let config = json!({
        "log": { "level": "warn", "timestamp": true },
        "dns": { "servers": [{ "type": "local", "tag": "local" }] },
        "inbounds": inbounds,
        "outbounds": outbounds,
        "route": {
            "rules": rules,
            "final": DIRECT_TAG,
            "auto_detect_interface": true,
            "default_domain_resolver": "local"
        }
    });
    Ok((config, failed))
}

fn outbound(p: &Profile, tag: &str) -> Result<Map<String, Value>> {
    let mut o = Map::new();
    o.insert("type".into(), json!(p.protocol.kind()));
    o.insert("tag".into(), json!(tag));
    o.insert("server".into(), json!(p.server));
    o.insert("server_port".into(), json!(p.port));

    match &p.protocol {
        Protocol::Vless { uuid, flow } => {
            o.insert("uuid".into(), json!(uuid));
            if let Some(flow) = flow {
                o.insert("flow".into(), json!(flow));
            }
            o.insert("packet_encoding".into(), json!("xudp"));
        }
        Protocol::Vmess {
            uuid,
            alter_id,
            security,
        } => {
            o.insert("uuid".into(), json!(uuid));
            o.insert("security".into(), json!(security));
            o.insert("alter_id".into(), json!(alter_id));
            o.insert("packet_encoding".into(), json!("xudp"));
        }
        Protocol::Trojan { password } => {
            o.insert("password".into(), json!(password));
        }
        Protocol::Shadowsocks { method, password } => {
            o.insert("method".into(), json!(method));
            o.insert("password".into(), json!(password));
        }
        Protocol::Hysteria2 {
            password,
            obfs_password,
        } => {
            o.insert("password".into(), json!(password));
            if let Some(pw) = obfs_password {
                o.insert(
                    "obfs".into(),
                    json!({ "type": "salamander", "password": pw }),
                );
            }
        }
    }

    let needs_tls = matches!(p.protocol, Protocol::Hysteria2 { .. });
    match (&p.tls, needs_tls) {
        (Some(tls), _) => {
            o.insert("tls".into(), tls_json(tls));
        }
        (None, true) => {
            o.insert("tls".into(), tls_json(&Tls::default()));
        }
        (None, false) => {}
    }

    if let Some(t) = transport_json(&p.transport) {
        if matches!(
            p.protocol,
            Protocol::Shadowsocks { .. } | Protocol::Hysteria2 { .. }
        ) {
            return Err(Error::Unsupported(format!(
                "{} does not support v2ray transports",
                p.protocol.kind()
            )));
        }
        o.insert("transport".into(), t);
    }
    Ok(o)
}

fn tls_json(tls: &Tls) -> Value {
    let mut t = Map::new();
    t.insert("enabled".into(), json!(true));
    if let Some(sni) = &tls.server_name {
        t.insert("server_name".into(), json!(sni));
    }
    if tls.insecure {
        t.insert("insecure".into(), json!(true));
    }
    if !tls.alpn.is_empty() {
        t.insert("alpn".into(), json!(tls.alpn));
    }
    if let Some(fp) = &tls.fingerprint {
        t.insert("utls".into(), json!({ "enabled": true, "fingerprint": fp }));
    }
    if let Some(r) = &tls.reality {
        t.insert(
            "reality".into(),
            json!({ "enabled": true, "public_key": r.public_key, "short_id": r.short_id }),
        );
    }
    Value::Object(t)
}

fn transport_json(t: &Transport) -> Option<Value> {
    Some(match t {
        Transport::Tcp => return None,
        Transport::Ws { path, host } => {
            let (path, early_data) = split_early_data(path);
            let mut w = Map::new();
            w.insert("type".into(), json!("ws"));
            w.insert("path".into(), json!(path));
            if let Some(h) = host {
                w.insert("headers".into(), json!({ "Host": h }));
            }
            if let Some(ed) = early_data {
                w.insert("max_early_data".into(), json!(ed));
                w.insert(
                    "early_data_header_name".into(),
                    json!("Sec-WebSocket-Protocol"),
                );
            }
            Value::Object(w)
        }
        Transport::Grpc { service_name } => json!({ "type": "grpc", "service_name": service_name }),
        Transport::Http { path, host } => {
            let mut h = Map::new();
            h.insert("type".into(), json!("http"));
            if !host.is_empty() {
                h.insert("host".into(), json!(host));
            }
            if !path.is_empty() {
                h.insert("path".into(), json!(path));
            }
            Value::Object(h)
        }
        Transport::HttpUpgrade { path, host } => {
            let mut h = Map::new();
            h.insert("type".into(), json!("httpupgrade"));
            h.insert("path".into(), json!(path));
            if let Some(host) = host {
                h.insert("host".into(), json!(host));
            }
            Value::Object(h)
        }
    })
}

/// Xray encodes WebSocket early data as `?ed=2048` in the path.
fn split_early_data(path: &str) -> (String, Option<u32>) {
    let path = if path.is_empty() { "/" } else { path };
    if let Some((base, query)) = path.split_once('?') {
        let ed = query
            .split('&')
            .find_map(|kv| kv.strip_prefix("ed=").and_then(|v| v.parse().ok()));
        if ed.is_some() {
            let rest: Vec<&str> = query
                .split('&')
                .filter(|kv| !kv.starts_with("ed="))
                .collect();
            let path = if rest.is_empty() {
                base.to_string()
            } else {
                format!("{base}?{}", rest.join("&"))
            };
            return (path, ed);
        }
    }
    (path.to_string(), None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::links::parse_link;
    use pretty_assertions::assert_eq;
    use std::path::PathBuf;
    use std::process::Command;

    fn opts() -> BuildOptions {
        BuildOptions {
            clash_api: Some("127.0.0.1:9090".into()),
            clash_secret: Some("s3cret".into()),
            log_level: None,
        }
    }

    fn sing_box() -> Option<PathBuf> {
        if let Ok(p) = std::env::var("V2T_SINGBOX") {
            return Some(p.into());
        }
        let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../vendor/sing-box");
        p.exists().then_some(p)
    }

    /// Validates the generated config with the real sing-box binary when available.
    fn sing_box_check(config: &Value) {
        let Some(bin) = sing_box() else {
            eprintln!("sing-box binary not found; skipping `sing-box check`");
            return;
        };
        let dir = std::env::temp_dir().join(format!("v2t-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("config.json");
        std::fs::write(&file, serde_json::to_vec_pretty(config).unwrap()).unwrap();
        let out = Command::new(bin)
            .arg("check")
            .arg("-c")
            .arg(&file)
            .output()
            .unwrap();
        std::fs::remove_dir_all(&dir).ok();
        assert!(
            out.status.success(),
            "sing-box check failed:\n{}\n{}",
            String::from_utf8_lossy(&out.stderr),
            serde_json::to_string_pretty(config).unwrap()
        );
    }

    fn golden(name: &str, actual: &Value) {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/golden")
            .join(format!("{name}.json"));
        if std::env::var("UPDATE_GOLDEN").is_ok() {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, serde_json::to_string_pretty(actual).unwrap() + "\n").unwrap();
        }
        let expected: Value = serde_json::from_str(
            &std::fs::read_to_string(&path)
                .unwrap_or_else(|_| panic!("missing golden {path:?}; run with UPDATE_GOLDEN=1")),
        )
        .unwrap();
        assert_eq!(&expected, actual);
    }

    const LINKS: &[(&str, &str)] = &[
        (
            "vless_reality",
            "vless://11111111-2222-3333-4444-555555555555@203.0.113.10:443?security=reality&sni=www.microsoft.com&fp=chrome&pbk=jNXHt1yRo0vDuchQlIP6Z0ZvjT3KtzVI-T4E7RoLJS0&sid=6ba85179e30d4fc2&flow=xtls-rprx-vision#R",
        ),
        (
            "vless_ws_tls",
            "vless://11111111-2222-3333-4444-555555555555@cdn.example.com:443?security=tls&type=ws&path=%2Fws%3Fed%3D2048&host=cdn.example.com#W",
        ),
        (
            "trojan_grpc",
            "trojan://pass@t.example.com:443?type=grpc&serviceName=svc&sni=t.example.com#G",
        ),
        (
            "shadowsocks",
            "ss://Y2hhY2hhMjAtaWV0Zi1wb2x5MTMwNTpzZWNyZXQ@198.51.100.4:8388#SS",
        ),
        (
            "hysteria2",
            "hy2://pw@hy.example.com:443?obfs=salamander&obfs-password=ob#HY",
        ),
        (
            "vless_httpupgrade",
            "vless://11111111-2222-3333-4444-555555555555@1.2.3.4:80?type=httpupgrade&path=%2Fup&host=h.example.com#U",
        ),
    ];

    #[test]
    fn tunnel_is_ipv4_only() {
        let profile = parse_link(LINKS[0].1).unwrap();
        let config = build_config(&profile, &Settings::default(), &opts()).unwrap();
        assert_eq!(config["dns"]["strategy"], "ipv4_only");
        assert_eq!(config["inbounds"][0]["address"], json!(["172.19.0.1/30"]));
    }

    #[test]
    fn quic_is_rejected_after_sniff() {
        let profile = parse_link(LINKS[0].1).unwrap();
        let config = build_config(&profile, &Settings::default(), &opts()).unwrap();
        assert_eq!(
            config["route"]["rules"],
            json!([
                { "action": "sniff" },
                { "protocol": "dns", "action": "hijack-dns" },
                { "ip_is_private": true, "outbound": "direct" },
                { "protocol": "quic", "action": "reject" },
                { "network": "udp", "port": 443, "action": "reject" }
            ])
        );

        let mut settings = Settings::default();
        settings.bypass_lan = false;
        let config = build_config(&profile, &settings, &opts()).unwrap();
        assert_eq!(
            config["route"]["rules"],
            json!([
                { "action": "sniff" },
                { "protocol": "dns", "action": "hijack-dns" },
                { "protocol": "quic", "action": "reject" },
                { "network": "udp", "port": 443, "action": "reject" }
            ])
        );
    }

    #[test]
    fn all_protocols_pass_sing_box_check() {
        for (name, link) in LINKS {
            let profile = parse_link(link).unwrap();
            let config = build_config(&profile, &Settings::default(), &opts()).unwrap();
            golden(name, &config);
            sing_box_check(&config);
        }
    }

    #[test]
    fn upstream_http_proxy_detour() {
        let profile = parse_link(LINKS[1].1).unwrap();
        let settings = Settings {
            upstream_proxy: Some(UpstreamProxy {
                host: "192.168.1.50".into(),
                port: 3128,
                username: Some("user".into()),
                password: Some("pw".into()),
                ..UpstreamProxy::default()
            }),
            dns_server: "tls://dns.google".into(),
            bypass_lan: false,
            ..Settings::default()
        };
        let config = build_config(&profile, &settings, &opts()).unwrap();
        assert_eq!(config["outbounds"][0]["detour"], "upstream");
        assert_eq!(config["outbounds"][1]["type"], "http");
        assert_eq!(config["outbounds"][1]["username"], "user");
        golden("upstream_http_proxy", &config);
        sing_box_check(&config);
    }

    #[test]
    fn upstream_rejects_quic_protocols() {
        let profile = parse_link(LINKS[4].1).unwrap();
        let settings = Settings {
            upstream_proxy: Some(UpstreamProxy {
                host: "p".into(),
                port: 8080,
                ..UpstreamProxy::default()
            }),
            ..Settings::default()
        };
        assert!(matches!(
            build_config(&profile, &settings, &opts()),
            Err(Error::Unsupported(_))
        ));
    }

    #[test]
    fn test_config_routes_each_listener_to_its_outbound() {
        let profiles: Vec<Profile> = LINKS.iter().map(|(_, l)| parse_link(l).unwrap()).collect();
        let entries: Vec<(u16, &Profile)> = profiles
            .iter()
            .enumerate()
            .map(|(i, p)| (20000 + i as u16, p))
            .collect();
        let (config, failed) = build_test_config(&entries, &Settings::default()).unwrap();
        assert!(failed.is_empty());
        assert_eq!(config["inbounds"].as_array().unwrap().len(), LINKS.len());
        assert_eq!(config["inbounds"][2]["listen_port"], 20002);
        assert_eq!(
            config["route"]["rules"][2],
            json!({"inbound": "in-2", "outbound": "out-2"})
        );
        assert_eq!(config["outbounds"][2]["tag"], "out-2");
        sing_box_check(&config);
    }

    #[test]
    fn test_config_reports_quic_behind_proxy() {
        let profiles: Vec<Profile> = LINKS.iter().map(|(_, l)| parse_link(l).unwrap()).collect();
        let entries: Vec<(u16, &Profile)> = profiles
            .iter()
            .enumerate()
            .map(|(i, p)| (20000 + i as u16, p))
            .collect();
        let settings = Settings {
            upstream_proxy: Some(UpstreamProxy {
                host: "10.0.0.1".into(),
                port: 3128,
                ..UpstreamProxy::default()
            }),
            ..Settings::default()
        };
        let (config, failed) = build_test_config(&entries, &settings).unwrap();
        assert_eq!(failed.len(), 1);
        assert_eq!(failed[0].0, profiles[4].id);
        assert_eq!(config["outbounds"][0]["detour"], "upstream");
        sing_box_check(&config);
    }

    #[test]
    fn dns_specs() {
        assert_eq!(
            remote_dns("1.1.1.1").unwrap(),
            json!({"type":"udp","tag":"remote","server":"1.1.1.1","detour":"proxy"})
        );
        assert_eq!(
            remote_dns("https://dns.google/dns-query").unwrap(),
            json!({"type":"https","tag":"remote","server":"dns.google","path":"/dns-query","domain_resolver":"local","detour":"proxy"})
        );
        assert_eq!(
            remote_dns("tcp://[2606:4700::1111]:53").unwrap()["server_port"],
            json!(53)
        );
        assert!(remote_dns("quic://x").is_err());
    }

    #[test]
    fn early_data_split() {
        assert_eq!(split_early_data("/ws?ed=2048"), ("/ws".into(), Some(2048)));
        assert_eq!(
            split_early_data("/ws?a=1&ed=10"),
            ("/ws?a=1".into(), Some(10))
        );
        assert_eq!(split_early_data(""), ("/".into(), None));
    }
}
