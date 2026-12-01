use std::collections::HashMap;

use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD};
use base64::Engine;
use percent_encoding::percent_decode_str;
use serde_json::Value;
use url::Url;

use crate::profile::{Profile, Protocol, Reality, Tls, Transport};
use crate::{Error, Result};

/// Parse a single share link (`vless://`, `vmess://`, `trojan://`, `ss://`,
/// `hysteria2://` / `hy2://`).
pub fn parse_link(link: &str) -> Result<Profile> {
    let link = link.trim();
    let scheme = link
        .split_once("://")
        .map(|(s, _)| s.to_ascii_lowercase())
        .ok_or_else(|| Error::InvalidLink("missing scheme".into()))?;
    match scheme.as_str() {
        "vless" => parse_vless(link),
        "vmess" => parse_vmess(link),
        "trojan" => parse_trojan(link),
        "ss" => parse_shadowsocks(link),
        "hysteria2" | "hy2" => parse_hysteria2(link),
        other => Err(Error::UnsupportedScheme(other.into())),
    }
}

/// Parse subscription content: either a plain list of links or a base64
/// encoded one. Lines that fail to parse are returned as errors alongside
/// the successful profiles so the UI can report them.
pub fn parse_subscription(content: &str, group: Option<&str>) -> (Vec<Profile>, Vec<String>) {
    let content = content.trim();
    let decoded;
    let text = if content.contains("://") {
        content
    } else {
        decoded = decode_base64(content).unwrap_or_default();
        decoded.as_str()
    };

    let mut profiles = Vec::new();
    let mut errors = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        match parse_link(line) {
            Ok(mut p) => {
                p.group = group.map(str::to_string);
                profiles.push(p);
            }
            Err(e) => errors.push(format!("{}: {e}", truncate(line, 40))),
        }
    }
    (profiles, errors)
}

/// Keep ids of servers that are still in the subscription. A server matches when
/// its name, host, and port are unchanged. Each existing id is used at most once.
pub fn reuse_profile_ids(existing: &[Profile], mut incoming: Vec<Profile>) -> Vec<Profile> {
    let mut used = std::collections::HashSet::new();
    for profile in &mut incoming {
        if let Some(old) = existing.iter().find(|candidate| {
            !used.contains(&candidate.id)
                && candidate.name == profile.name
                && candidate.server == profile.server
                && candidate.port == profile.port
        }) {
            profile.id = old.id.clone();
            used.insert(old.id.clone());
        }
    }
    incoming
}

fn truncate(s: &str, n: usize) -> String {
    match s.char_indices().nth(n) {
        Some((i, _)) => format!("{}...", &s[..i]),
        None => s.to_string(),
    }
}

fn decode_base64(s: &str) -> Option<String> {
    let cleaned: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    [STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD]
        .iter()
        .find_map(|engine| engine.decode(&cleaned).ok())
        .and_then(|bytes| String::from_utf8(bytes).ok())
}

fn decode(s: &str) -> String {
    percent_decode_str(s).decode_utf8_lossy().into_owned()
}

fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

struct UrlParts {
    user: String,
    host: String,
    port: u16,
    name: String,
    query: HashMap<String, String>,
}

fn split_url(link: &str, default_name: &str) -> Result<UrlParts> {
    let url = Url::parse(link).map_err(|e| Error::InvalidLink(e.to_string()))?;
    let host = match url.host() {
        Some(url::Host::Ipv6(ip)) => ip.to_string(),
        Some(h) => h.to_string(),
        None => return Err(Error::InvalidLink("missing host".into())),
    };
    let port = url
        .port()
        .ok_or_else(|| Error::InvalidLink("missing port".into()))?;
    let name = url
        .fragment()
        .map(decode)
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| format!("{default_name} {host}"));
    let query = url.query_pairs().into_owned().collect();
    Ok(UrlParts {
        user: decode(url.username()),
        host,
        port,
        name,
        query,
    })
}

fn non_empty(v: Option<&String>) -> Option<String> {
    v.filter(|s| !s.is_empty()).cloned()
}

fn split_list(v: Option<&String>) -> Vec<String> {
    v.map(|s| {
        s.split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect()
    })
    .unwrap_or_default()
}

fn truthy(v: Option<&String>) -> bool {
    matches!(v.map(String::as_str), Some("1" | "true" | "True"))
}

/// Build transport from Xray-style `type`, `path`, `host`, `serviceName` keys.
fn transport_from(
    net: &str,
    path: Option<String>,
    host: Option<String>,
    service_name: Option<String>,
    header_type: Option<&str>,
) -> Result<Transport> {
    let path = path.unwrap_or_default();
    Ok(match net {
        "" | "tcp" | "raw" => match header_type {
            None | Some("" | "none") => Transport::Tcp,
            Some(other) => return Err(Error::Unsupported(format!("tcp header type `{other}`"))),
        },
        "ws" | "websocket" => Transport::Ws { path, host },
        "grpc" | "gun" => Transport::Grpc {
            service_name: service_name.unwrap_or_default(),
        },
        "http" | "h2" => Transport::Http {
            path,
            host: host
                .map(|h| h.split(',').map(|s| s.trim().to_string()).collect())
                .unwrap_or_default(),
        },
        "httpupgrade" => Transport::HttpUpgrade { path, host },
        other => return Err(Error::Unsupported(format!("transport `{other}`"))),
    })
}

fn tls_from(q: &HashMap<String, String>, security: &str) -> Result<Option<Tls>> {
    let base = |q: &HashMap<String, String>| Tls {
        server_name: non_empty(q.get("sni")).or_else(|| non_empty(q.get("peer"))),
        insecure: truthy(q.get("allowInsecure")) || truthy(q.get("insecure")),
        alpn: split_list(q.get("alpn")),
        fingerprint: non_empty(q.get("fp")),
        reality: None,
    };
    Ok(match security {
        "" | "none" => None,
        "tls" | "xtls" => Some(base(q)),
        "reality" => {
            let public_key = non_empty(q.get("pbk"))
                .ok_or_else(|| Error::InvalidLink("reality link without pbk".into()))?;
            let mut tls = base(q);
            tls.fingerprint.get_or_insert_with(|| "chrome".into());
            tls.reality = Some(Reality {
                public_key,
                short_id: q.get("sid").cloned().unwrap_or_default(),
            });
            Some(tls)
        }
        other => return Err(Error::Unsupported(format!("security `{other}`"))),
    })
}

fn transport_from_query(q: &HashMap<String, String>) -> Result<Transport> {
    transport_from(
        q.get("type").map(String::as_str).unwrap_or("tcp"),
        non_empty(q.get("path")),
        non_empty(q.get("host")),
        non_empty(q.get("serviceName")),
        q.get("headerType").map(String::as_str),
    )
}

fn parse_vless(link: &str) -> Result<Profile> {
    let u = split_url(link, "VLESS")?;
    if u.user.is_empty() {
        return Err(Error::InvalidLink("missing uuid".into()));
    }
    let security = u
        .query
        .get("security")
        .map(String::as_str)
        .unwrap_or("none");
    Ok(Profile {
        id: new_id(),
        name: u.name,
        group: None,
        server: u.host,
        port: u.port,
        protocol: Protocol::Vless {
            uuid: u.user,
            flow: non_empty(u.query.get("flow")),
        },
        transport: transport_from_query(&u.query)?,
        tls: tls_from(&u.query, security)?,
    })
}

fn parse_trojan(link: &str) -> Result<Profile> {
    let u = split_url(link, "Trojan")?;
    if u.user.is_empty() {
        return Err(Error::InvalidLink("missing password".into()));
    }
    let security = u.query.get("security").map(String::as_str).unwrap_or("tls");
    Ok(Profile {
        id: new_id(),
        name: u.name,
        group: None,
        server: u.host,
        port: u.port,
        protocol: Protocol::Trojan { password: u.user },
        transport: transport_from_query(&u.query)?,
        tls: tls_from(&u.query, security)?,
    })
}

fn parse_hysteria2(link: &str) -> Result<Profile> {
    let u = split_url(link, "Hysteria2")?;
    let obfs_password = match u.query.get("obfs").map(String::as_str) {
        None | Some("" | "none") => None,
        Some("salamander") => non_empty(u.query.get("obfs-password")),
        Some(other) => return Err(Error::Unsupported(format!("hysteria2 obfs `{other}`"))),
    };
    let mut tls = tls_from(&u.query, "tls")?.unwrap_or_default();
    if tls.alpn.is_empty() {
        tls.alpn.push("h3".into());
    }
    Ok(Profile {
        id: new_id(),
        name: u.name,
        group: None,
        server: u.host,
        port: u.port,
        protocol: Protocol::Hysteria2 {
            password: u.user,
            obfs_password,
        },
        transport: Transport::Tcp,
        tls: Some(tls),
    })
}

fn parse_shadowsocks(link: &str) -> Result<Profile> {
    let body = &link[link.find("://").unwrap() + 3..];
    let (body, name) = match body.split_once('#') {
        Some((b, n)) => (b, Some(decode(n))),
        None => (body, None),
    };
    let (body, query) = match body.split_once('?') {
        Some((b, q)) => (b, q),
        None => (body.trim_end_matches('/'), ""),
    };
    if query.split('&').any(|kv| kv.starts_with("plugin=")) {
        return Err(Error::Unsupported("shadowsocks plugins".into()));
    }
    let body = body.trim_end_matches('/');

    // SIP002: base64(method:password)@host:port, or the legacy fully encoded form.
    let (userinfo, hostport) = match body.rsplit_once('@') {
        Some((user, hp)) => {
            let user = decode(user);
            let user = if user.contains(':') {
                user
            } else {
                decode_base64(&user).ok_or_else(|| Error::InvalidLink("bad ss userinfo".into()))?
            };
            (user, hp.to_string())
        }
        None => {
            let full =
                decode_base64(body).ok_or_else(|| Error::InvalidLink("bad ss body".into()))?;
            let (user, hp) = full
                .rsplit_once('@')
                .ok_or_else(|| Error::InvalidLink("missing host".into()))?;
            (user.to_string(), hp.to_string())
        }
    };
    let (method, password) = userinfo
        .split_once(':')
        .ok_or_else(|| Error::InvalidLink("missing ss method".into()))?;
    let (host, port) = hostport
        .rsplit_once(':')
        .ok_or_else(|| Error::InvalidLink("missing port".into()))?;
    let host = host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_string();
    let port: u16 = port
        .parse()
        .map_err(|_| Error::InvalidLink("bad port".into()))?;
    Ok(Profile {
        id: new_id(),
        name: name
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| format!("Shadowsocks {host}")),
        group: None,
        server: host,
        port,
        protocol: Protocol::Shadowsocks {
            method: method.to_string(),
            password: password.to_string(),
        },
        transport: Transport::Tcp,
        tls: None,
    })
}

fn parse_vmess(link: &str) -> Result<Profile> {
    let body = &link[link.find("://").unwrap() + 3..];
    let json = decode_base64(body.split('#').next().unwrap_or(body))
        .ok_or_else(|| Error::InvalidLink("vmess body is not base64".into()))?;
    let v: Value =
        serde_json::from_str(&json).map_err(|e| Error::InvalidLink(format!("vmess json: {e}")))?;

    // Values may be strings or numbers depending on the generator.
    let field = |k: &str| -> Option<String> {
        match v.get(k)? {
            Value::String(s) if !s.is_empty() => Some(s.clone()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        }
    };
    let server = field("add").ok_or_else(|| Error::InvalidLink("vmess missing add".into()))?;
    let port = field("port")
        .and_then(|p| p.parse().ok())
        .ok_or_else(|| Error::InvalidLink("vmess missing port".into()))?;
    let uuid = field("id").ok_or_else(|| Error::InvalidLink("vmess missing id".into()))?;
    let net = field("net").unwrap_or_else(|| "tcp".into());
    let host = field("host");
    let path = field("path");
    let transport = match net.as_str() {
        "grpc" => transport_from("grpc", None, None, path, None)?,
        _ => transport_from(&net, path, host, None, field("type").as_deref())?,
    };

    let mut q = HashMap::new();
    for (vk, qk) in [("sni", "sni"), ("alpn", "alpn"), ("fp", "fp")] {
        if let Some(val) = field(vk) {
            q.insert(qk.to_string(), val);
        }
    }
    if v.get("allowInsecure")
        .is_some_and(|a| a == true || a == "1" || a == "true")
    {
        q.insert("allowInsecure".into(), "1".into());
    }
    let tls = tls_from(&q, field("tls").as_deref().unwrap_or("none"))?;

    Ok(Profile {
        id: new_id(),
        name: field("ps").unwrap_or_else(|| format!("VMess {server}")),
        group: None,
        server,
        port,
        protocol: Protocol::Vmess {
            uuid,
            alter_id: field("aid").and_then(|a| a.parse().ok()).unwrap_or(0),
            security: field("scy").unwrap_or_else(|| "auto".into()),
        },
        transport,
        tls,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    fn strip_id(mut p: Profile) -> Profile {
        p.id.clear();
        p
    }

    #[test]
    fn vless_reality() {
        let p = strip_id(
            parse_link(
                "vless://11111111-2222-3333-4444-555555555555@example.com:443\
                 ?encryption=none&security=reality&sni=www.microsoft.com&fp=firefox\
                 &pbk=PUBKEY&sid=ab12&type=tcp&flow=xtls-rprx-vision#My%20Server",
            )
            .unwrap(),
        );
        assert_eq!(
            p,
            Profile {
                id: String::new(),
                name: "My Server".into(),
                group: None,
                server: "example.com".into(),
                port: 443,
                protocol: Protocol::Vless {
                    uuid: "11111111-2222-3333-4444-555555555555".into(),
                    flow: Some("xtls-rprx-vision".into()),
                },
                transport: Transport::Tcp,
                tls: Some(Tls {
                    server_name: Some("www.microsoft.com".into()),
                    insecure: false,
                    alpn: vec![],
                    fingerprint: Some("firefox".into()),
                    reality: Some(Reality {
                        public_key: "PUBKEY".into(),
                        short_id: "ab12".into()
                    }),
                }),
            }
        );
    }

    #[test]
    fn vless_ws_tls_ipv6() {
        let p = parse_link(
            "vless://uuid@[2001:db8::1]:8443?security=tls&type=ws&path=%2Fws&host=cdn.example.com&alpn=h2,http/1.1",
        )
        .unwrap();
        assert_eq!(p.server, "2001:db8::1");
        assert_eq!(
            p.transport,
            Transport::Ws {
                path: "/ws".into(),
                host: Some("cdn.example.com".into())
            }
        );
        assert_eq!(p.tls.unwrap().alpn, vec!["h2", "http/1.1"]);
        assert_eq!(p.name, "VLESS 2001:db8::1");
    }

    #[test]
    fn vless_grpc_no_tls() {
        let p = parse_link("vless://uuid@1.2.3.4:80?type=grpc&serviceName=svc").unwrap();
        assert_eq!(
            p.transport,
            Transport::Grpc {
                service_name: "svc".into()
            }
        );
        assert!(p.tls.is_none());
    }

    #[test]
    fn vless_rejects_xhttp() {
        assert!(matches!(
            parse_link("vless://uuid@1.2.3.4:80?type=xhttp"),
            Err(Error::Unsupported(_))
        ));
    }

    #[test]
    fn vmess_json() {
        let json = r#"{"v":"2","ps":"vm","add":"vm.example.com","port":"443","id":"abcd","aid":0,"scy":"auto","net":"ws","type":"none","host":"h.example.com","path":"/p","tls":"tls","sni":"s.example.com"}"#;
        let link = format!("vmess://{}", STANDARD.encode(json));
        let p = parse_link(&link).unwrap();
        assert_eq!(p.name, "vm");
        assert_eq!(p.port, 443);
        assert_eq!(
            p.protocol,
            Protocol::Vmess {
                uuid: "abcd".into(),
                alter_id: 0,
                security: "auto".into()
            }
        );
        assert_eq!(
            p.transport,
            Transport::Ws {
                path: "/p".into(),
                host: Some("h.example.com".into())
            }
        );
        assert_eq!(p.tls.unwrap().server_name.as_deref(), Some("s.example.com"));
    }

    #[test]
    fn vmess_numeric_port_grpc() {
        let json = r#"{"add":"1.1.1.1","port":8080,"id":"x","net":"grpc","path":"svc"}"#;
        let p = parse_link(&format!("vmess://{}", URL_SAFE_NO_PAD.encode(json))).unwrap();
        assert_eq!(p.port, 8080);
        assert_eq!(
            p.transport,
            Transport::Grpc {
                service_name: "svc".into()
            }
        );
    }

    #[test]
    fn trojan_defaults_to_tls() {
        let p = parse_link("trojan://p%40ss@t.example.com:443?sni=sni.example.com#T").unwrap();
        assert_eq!(
            p.protocol,
            Protocol::Trojan {
                password: "p@ss".into()
            }
        );
        assert_eq!(
            p.tls.unwrap().server_name.as_deref(),
            Some("sni.example.com")
        );
    }

    #[test]
    fn shadowsocks_sip002() {
        let user = URL_SAFE_NO_PAD.encode("chacha20-ietf-poly1305:secret");
        let p = parse_link(&format!("ss://{user}@ss.example.com:8388#SS")).unwrap();
        assert_eq!(p.server, "ss.example.com");
        assert_eq!(p.port, 8388);
        assert_eq!(
            p.protocol,
            Protocol::Shadowsocks {
                method: "chacha20-ietf-poly1305".into(),
                password: "secret".into()
            }
        );
    }

    #[test]
    fn shadowsocks_plain_userinfo_2022() {
        let p = parse_link("ss://2022-blake3-aes-128-gcm:a%2Bb%3D@1.2.3.4:443").unwrap();
        assert_eq!(
            p.protocol,
            Protocol::Shadowsocks {
                method: "2022-blake3-aes-128-gcm".into(),
                password: "a+b=".into()
            }
        );
    }

    #[test]
    fn shadowsocks_legacy() {
        let body = STANDARD.encode("aes-256-gcm:pw@10.0.0.1:1234");
        let p = parse_link(&format!("ss://{body}#Legacy")).unwrap();
        assert_eq!(p.server, "10.0.0.1");
        assert_eq!(p.port, 1234);
        assert_eq!(p.name, "Legacy");
    }

    #[test]
    fn shadowsocks_plugin_rejected() {
        let user = STANDARD.encode("aes-256-gcm:pw");
        assert!(parse_link(&format!("ss://{user}@h:1/?plugin=obfs-local")).is_err());
    }

    #[test]
    fn hysteria2() {
        let p = parse_link(
            "hy2://pw@hy.example.com:443?sni=hy.example.com&insecure=1&obfs=salamander&obfs-password=ob#HY",
        )
        .unwrap();
        assert_eq!(
            p.protocol,
            Protocol::Hysteria2 {
                password: "pw".into(),
                obfs_password: Some("ob".into())
            }
        );
        let tls = p.tls.unwrap();
        assert!(tls.insecure);
        assert_eq!(tls.alpn, vec!["h3"]);
    }

    #[test]
    fn subscription_base64_with_bad_line() {
        let list = "vless://u@a.com:443?security=tls#A\nfoo://bar\ntrojan://p@b.com:443#B\n";
        let (profiles, errors) = parse_subscription(&STANDARD.encode(list), Some("sub"));
        assert_eq!(profiles.len(), 2);
        assert_eq!(errors.len(), 1);
        assert!(profiles.iter().all(|p| p.group.as_deref() == Some("sub")));
    }

    #[test]
    fn subscription_plain() {
        let (profiles, errors) = parse_subscription("trojan://p@b.com:443#B", None);
        assert_eq!(profiles.len(), 1);
        assert!(errors.is_empty());
    }

    #[test]
    fn unsupported_scheme() {
        assert!(matches!(
            parse_link("wireguard://x"),
            Err(Error::UnsupportedScheme(_))
        ));
    }

    #[test]
    fn pin_server_ip_keeps_hostname() {
        let mut p =
            parse_link("vless://u@cdn.example.com:443?security=tls&type=ws&path=/w").unwrap();
        p.pin_server_ip("9.9.9.9".parse().unwrap());
        assert_eq!(p.server, "9.9.9.9");
        assert_eq!(
            p.tls.as_ref().unwrap().server_name.as_deref(),
            Some("cdn.example.com")
        );
        assert_eq!(
            p.transport,
            Transport::Ws {
                path: "/w".into(),
                host: Some("cdn.example.com".into())
            }
        );
    }

    #[test]
    fn subscription_update_reuses_matching_ids_and_drops_removed_servers() {
        let url = "https://example.com/sub";
        let mut kept = parse_link("trojan://p@a.example:443#Alpha").unwrap();
        kept.id = "keep".into();
        kept.group = Some(url.into());
        let mut gone = parse_link("trojan://p@b.example:443#Beta").unwrap();
        gone.id = "gone".into();
        gone.group = Some(url.into());

        let (incoming, errors) = parse_subscription(
            "trojan://p@a.example:443#Alpha\ntrojan://p@c.example:443#Gamma\n",
            Some(url),
        );
        assert!(errors.is_empty());
        let incoming = reuse_profile_ids(&[kept.clone(), gone.clone()], incoming);

        let mut profiles = vec![kept, gone];
        profiles.retain(|p| p.group.as_deref() != Some(url));
        profiles.extend(incoming);

        assert_eq!(profiles.len(), 2);
        assert!(profiles.iter().any(|p| p.id == "keep" && p.name == "Alpha"));
        assert!(profiles.iter().all(|p| p.id != "gone"));
        assert!(profiles.iter().any(|p| p.name == "Gamma" && p.id != "keep"));
    }

    #[test]
    fn reuse_profile_ids_uses_each_existing_id_once() {
        let mut first = parse_link("trojan://p@a.example:443#Same").unwrap();
        first.id = "one".into();
        let mut second = parse_link("trojan://p@a.example:443#Same").unwrap();
        second.id = "two".into();
        let (incoming, _) = parse_subscription(
            "trojan://p@a.example:443#Same\ntrojan://p@a.example:443#Same\n",
            None,
        );
        let ids: Vec<_> = reuse_profile_ids(&[first, second], incoming)
            .into_iter()
            .map(|p| p.id)
            .collect();
        assert_eq!(ids.len(), 2);
        assert!(ids.contains(&"one".to_string()));
        assert!(ids.contains(&"two".to_string()));
        assert_ne!(ids[0], ids[1]);
    }
}
