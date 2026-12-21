use crate::models::{NodeParams, Protocol, ProxyNode};
use base64::{
    engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD},
    Engine,
};
use percent_encoding::{percent_decode_str, utf8_percent_encode, AsciiSet, CONTROLS};
use regex::Regex;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;
use url::Url;

const FRAGMENT_ENCODE_SET: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'%')
    .add(b'<')
    .add(b'>')
    .add(b'`')
    .add(b'|')
    .add(b'[')
    .add(b']')
    .add(b'{')
    .add(b'}');

fn uri_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)\b(?:vless|vmess|ss|trojan|hy2|hysteria2)://[^\s<>'\x22]+")
            .expect("valid proxy URI regex")
    })
}

pub fn try_decode_base64_str(input: &str) -> Option<String> {
    let cleaned: String = input
        .trim()
        .trim_start_matches('\u{feff}')
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();

    if cleaned.len() < 12 {
        return None;
    }

    // Quick heuristic: must look like base64 alphabet (with optional '=' padding)
    if !cleaned
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'-' | b'_' | b'='))
    {
        return None;
    }

    let decoded = STANDARD
        .decode(&cleaned)
        .or_else(|_| STANDARD_NO_PAD.decode(cleaned.trim_end_matches('=')))
        .or_else(|_| URL_SAFE.decode(&cleaned))
        .or_else(|_| URL_SAFE_NO_PAD.decode(cleaned.trim_end_matches('=')))
        .ok()?;

    String::from_utf8(decoded).ok()
}

pub fn decode_subscription_payload(raw: &str) -> String {
    let trimmed = raw.trim().trim_start_matches('\u{feff}');
    if trimmed.is_empty() {
        return String::new();
    }

    let mut out = String::new();

    // If raw content already has plain proxy URIs, keep it AND still inspect Base64 lines
    let has_plain_uris = uri_regex().is_match(trimmed);
    if has_plain_uris {
        out.push_str(trimmed);
        out.push('\n');
    } else if let Some(decoded) = try_decode_base64_str(trimmed) {
        if uri_regex().is_match(&decoded) {
            out.push_str(&decoded);
            out.push('\n');
            return out;
        }
        // Handle double-encoded Base64 subscriptions
        if let Some(decoded2) = try_decode_base64_str(&decoded) {
            if uri_regex().is_match(&decoded2) {
                out.push_str(&decoded2);
                out.push('\n');
                return out;
            }
        }
        out.push_str(&decoded);
        out.push('\n');
    } else {
        out.push_str(trimmed);
        out.push('\n');
    }

    // Also decode individual Base64-encoded lines inside mixed files
    for line in trimmed.lines() {
        let l = line.trim();
        if l.is_empty() || l.starts_with('#') || l.contains("://") {
            continue;
        }
        if let Some(decoded_line) = try_decode_base64_str(l) {
            if uri_regex().is_match(&decoded_line) {
                out.push_str(&decoded_line);
                out.push('\n');
            }
        }
    }

    out
}

fn unescape_html_entities(input: &str) -> String {
    if !input.contains('&') && !input.contains("<br") {
        return input.to_string();
    }
    input
        .replace("&amp;", "&")
        .replace("&#38;", "&")
        .replace("&#x26;", "&")
        .replace("&#X26;", "&")
        .replace("&quot;", "\"")
        .replace("&#34;", "\"")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("<br/>", "\n")
        .replace("<br>", "\n")
}

pub fn extract_raw_uris(payload: &str) -> Vec<String> {
    let decoded = decode_subscription_payload(payload);
    let cleaned = unescape_html_entities(&decoded);
    let mut uris = Vec::new();
    for m in uri_regex().find_iter(&cleaned) {
        let candidate = m
            .as_str()
            .trim_end_matches([',', ';', ')', ']', '`', '\'', '"', '.']);
        if !candidate.is_empty() {
            uris.push(candidate.to_string());
        }
    }
    uris
}

pub fn extract_unique_nodes(payload: &str) -> Vec<ProxyNode> {
    let uris = extract_raw_uris(payload);
    deduplicate_nodes(uris.iter().filter_map(|u| parse_uri(u)))
}

pub fn deduplicate_nodes<I>(nodes: I) -> Vec<ProxyNode>
where
    I: IntoIterator<Item = ProxyNode>,
{
    let mut seen = HashSet::new();
    let mut unique = Vec::new();
    for node in nodes {
        if seen.insert(node.id.clone()) {
            unique.push(node);
        }
    }
    unique
}

pub fn parse_uri(uri: &str) -> Option<ProxyNode> {
    let trimmed = uri.trim();
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("vless://") {
        parse_vless(trimmed)
    } else if lower.starts_with("vmess://") {
        parse_vmess(trimmed)
    } else if lower.starts_with("trojan://") {
        parse_trojan(trimmed)
    } else if lower.starts_with("ss://") {
        parse_shadowsocks(trimmed)
    } else if lower.starts_with("hy2://") || lower.starts_with("hysteria2://") {
        parse_hysteria2(trimmed)
    } else {
        None
    }
}

fn clean_host(host: &str) -> String {
    host.trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.')
        .to_ascii_lowercase()
}

fn strip_fragment(uri: &str) -> String {
    match uri.split_once('#') {
        Some((before, _)) => before.to_string(),
        None => uri.to_string(),
    }
}

fn query_map(url: &Url) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for (k, v) in url.query_pairs() {
        let key = k.to_ascii_lowercase();
        let val = v.trim().to_string();
        if !val.is_empty() {
            map.insert(key, val);
        }
    }
    map
}

fn parse_bool_flag(val: Option<&String>) -> bool {
    matches!(
        val.map(|s| s.to_ascii_lowercase()).as_deref(),
        Some("1") | Some("true") | Some("yes")
    )
}

fn split_alpn(val: Option<&String>) -> Vec<String> {
    val.map(|s| {
        s.split(',')
            .map(|p| p.trim().to_string())
            .filter(|p| !p.is_empty())
            .collect()
    })
    .unwrap_or_default()
}

fn decode_remark(fragment: Option<&str>) -> Option<String> {
    fragment
        .map(|f| percent_decode_str(f).decode_utf8_lossy().trim().to_string())
        .filter(|s| !s.is_empty())
}

fn parse_vless(uri: &str) -> Option<ProxyNode> {
    let parsed = Url::parse(uri).ok()?;
    let host = clean_host(parsed.host_str()?);
    let port = parsed.port()?;
    if host.is_empty() || port == 0 {
        return None;
    }

    let uuid = percent_decode_str(parsed.username())
        .decode_utf8_lossy()
        .trim()
        .to_string();
    if uuid.is_empty() {
        return None;
    }

    let q = query_map(&parsed);
    let security = q
        .get("security")
        .cloned()
        .map(|s| s.to_ascii_lowercase())
        .or_else(|| Some("none".to_string()));
    let transport = q
        .get("type")
        .cloned()
        .map(|s| s.to_ascii_lowercase())
        .or_else(|| Some("tcp".to_string()));
    let sni = q
        .get("sni")
        .or_else(|| q.get("servername"))
        .map(|s| clean_host(s))
        .filter(|s| !s.is_empty());
    let ws_host = q
        .get("host")
        .map(|s| clean_host(s))
        .filter(|s| !s.is_empty());
    let pbk = q.get("pbk").cloned();
    let sid = q.get("sid").cloned();
    let spx = q.get("spx").cloned();
    let fp = q.get("fp").cloned();
    let flow = q.get("flow").cloned();
    let path = q.get("path").cloned();
    let service_name = q.get("servicename").cloned();
    let header_type = q.get("headertype").cloned();
    let mode = q.get("mode").cloned();
    let encryption = q
        .get("encryption")
        .cloned()
        .unwrap_or_else(|| "none".to_string());
    let alpn = split_alpn(q.get("alpn"));
    let allow_insecure = parse_bool_flag(q.get("allowinsecure").or_else(|| q.get("insecure")));

    let raw_uri = strip_fragment(uri);
    let id = format!(
        "vless|{}|{}|{}|{}|{}|{}|{}",
        host,
        port,
        uuid,
        security.as_deref().unwrap_or(""),
        transport.as_deref().unwrap_or(""),
        sni.as_deref().unwrap_or(""),
        pbk.as_deref().unwrap_or("")
    );

    Some(ProxyNode {
        id,
        raw_uri,
        protocol: Protocol::Vless,
        host,
        port,
        sni,
        ws_host,
        security,
        transport,
        original_remark: decode_remark(parsed.fragment()),
        params: NodeParams::Vless {
            uuid,
            encryption,
            flow,
            pbk,
            sid,
            spx,
            fp,
            path,
            service_name,
            alpn,
            allow_insecure,
            header_type,
            mode,
        },
    })
}

fn json_str(v: &Value, keys: &[&str]) -> Option<String> {
    for k in keys {
        if let Some(val) = v.get(*k) {
            match val {
                Value::String(s) if !s.trim().is_empty() => return Some(s.trim().to_string()),
                Value::Number(n) => return Some(n.to_string()),
                _ => {}
            }
        }
    }
    None
}

fn json_u16(v: &Value, keys: &[&str]) -> Option<u16> {
    for k in keys {
        if let Some(val) = v.get(*k) {
            match val {
                Value::Number(n) => {
                    if let Some(u) = n.as_u64() {
                        if let Ok(p) = u16::try_from(u) {
                            return Some(p);
                        }
                    }
                }
                Value::String(s) => {
                    if let Ok(p) = s.trim().parse::<u16>() {
                        return Some(p);
                    }
                }
                _ => {}
            }
        }
    }
    None
}

fn parse_vmess(uri: &str) -> Option<ProxyNode> {
    let b64_part = uri
        .get(8..)? // after "vmess://"
        .split('#')
        .next()?
        .trim();
    let decoded = try_decode_base64_str(b64_part)?;
    let v: Value = serde_json::from_str(&decoded).ok()?;

    let host = clean_host(&json_str(&v, &["add", "address", "host_addr"])?);
    let port = json_u16(&v, &["port"])?;
    let uuid = json_str(&v, &["id"])?;
    if host.is_empty() || port == 0 || uuid.is_empty() {
        return None;
    }

    let alter_id = json_u16(&v, &["aid", "alterId"]).unwrap_or(0);
    let cipher = json_str(&v, &["scy", "security"]).unwrap_or_else(|| "auto".to_string());
    let transport = json_str(&v, &["net"])
        .map(|s| s.to_ascii_lowercase())
        .or_else(|| Some("tcp".to_string()));
    let tls_raw = json_str(&v, &["tls"]).map(|s| s.to_ascii_lowercase());
    let security = match tls_raw.as_deref() {
        Some("tls") | Some("true") | Some("1") => Some("tls".to_string()),
        Some("reality") => Some("reality".to_string()),
        _ => Some("none".to_string()),
    };
    let sni = json_str(&v, &["sni"])
        .map(|s| clean_host(&s))
        .filter(|s| !s.is_empty());
    let ws_host = json_str(&v, &["host"])
        .map(|s| clean_host(&s))
        .filter(|s| !s.is_empty());
    let path = json_str(&v, &["path"]);
    let fp = json_str(&v, &["fp"]);
    let header_type = json_str(&v, &["type"]);
    let alpn = json_str(&v, &["alpn"])
        .map(|s| {
            s.split(',')
                .map(|x| x.trim().to_string())
                .filter(|x| !x.is_empty())
                .collect()
        })
        .unwrap_or_default();
    let allow_insecure = json_str(&v, &["skip-cert-verify", "allowInsecure"])
        .map(|s| matches!(s.to_ascii_lowercase().as_str(), "1" | "true"))
        .unwrap_or(false);
    let original_remark = json_str(&v, &["ps"]);

    let id = format!(
        "vmess|{}|{}|{}|{}|{}|{}",
        host,
        port,
        uuid,
        transport.as_deref().unwrap_or(""),
        sni.as_deref().or(ws_host.as_deref()).unwrap_or(""),
        path.as_deref().unwrap_or("")
    );

    Some(ProxyNode {
        id,
        raw_uri: strip_fragment(uri),
        protocol: Protocol::Vmess,
        host,
        port,
        sni,
        ws_host,
        security,
        transport,
        original_remark,
        params: NodeParams::Vmess {
            uuid,
            alter_id,
            cipher,
            path,
            fp,
            alpn,
            allow_insecure,
            header_type,
        },
    })
}

fn parse_trojan(uri: &str) -> Option<ProxyNode> {
    let parsed = Url::parse(uri).ok()?;
    let host = clean_host(parsed.host_str()?);
    let port = parsed.port().unwrap_or(443);
    if host.is_empty() || port == 0 {
        return None;
    }

    let password = percent_decode_str(parsed.username())
        .decode_utf8_lossy()
        .trim()
        .to_string();
    if password.is_empty() {
        return None;
    }

    let q = query_map(&parsed);
    let security = q
        .get("security")
        .cloned()
        .map(|s| s.to_ascii_lowercase())
        .or_else(|| Some("tls".to_string()));
    let transport = q
        .get("type")
        .cloned()
        .map(|s| s.to_ascii_lowercase())
        .or_else(|| Some("tcp".to_string()));
    let sni = q
        .get("sni")
        .or_else(|| q.get("peer"))
        .map(|s| clean_host(s))
        .filter(|s| !s.is_empty());
    let ws_host = q
        .get("host")
        .map(|s| clean_host(s))
        .filter(|s| !s.is_empty());
    let fp = q.get("fp").cloned();
    let path = q.get("path").cloned();
    let service_name = q.get("servicename").cloned();
    let alpn = split_alpn(q.get("alpn"));
    let allow_insecure = parse_bool_flag(q.get("allowinsecure").or_else(|| q.get("insecure")));

    let raw_uri = strip_fragment(uri);
    let id = format!(
        "trojan|{}|{}|{}|{}|{}",
        host,
        port,
        password,
        transport.as_deref().unwrap_or(""),
        sni.as_deref().unwrap_or("")
    );

    Some(ProxyNode {
        id,
        raw_uri,
        protocol: Protocol::Trojan,
        host,
        port,
        sni,
        ws_host,
        security,
        transport,
        original_remark: decode_remark(parsed.fragment()),
        params: NodeParams::Trojan {
            password,
            fp,
            path,
            service_name,
            alpn,
            allow_insecure,
        },
    })
}

fn parse_shadowsocks(uri: &str) -> Option<ProxyNode> {
    let (without_frag, frag) = match uri.split_once('#') {
        Some((l, r)) => (l, Some(r)),
        None => (uri, None),
    };
    let rest = without_frag.get(5..)?; // after "ss://"

    let (body, query_part) = match rest.split_once('?') {
        Some((b, q)) => (b, Some(q)),
        None => (rest, None),
    };

    let (method, password, host, port) = if let Some((userinfo_raw, hostport)) = body.rsplit_once('@')
    {
        // SIP002: base64(method:password)@host:port OR plain method:password@host:port
        let decoded_userinfo = try_decode_base64_str(userinfo_raw)
            .filter(|s| s.contains(':'))
            .unwrap_or_else(|| percent_decode_str(userinfo_raw).decode_utf8_lossy().to_string());
        let (method, password) = decoded_userinfo.split_once(':')?;
        let (host, port) = split_host_port(hostport)?;
        (method.trim().to_string(), password.to_string(), host, port)
    } else {
        // Legacy: base64(method:password@host:port)
        let decoded = try_decode_base64_str(body)?;
        let (userinfo, hostport) = decoded.rsplit_once('@')?;
        let (method, password) = userinfo.split_once(':')?;
        let (host, port) = split_host_port(hostport)?;
        (method.trim().to_string(), password.to_string(), host, port)
    };

    if method.is_empty() || host.is_empty() || port == 0 {
        return None;
    }

    let plugin = query_part.and_then(|q| {
        url::form_urlencoded::parse(q.as_bytes())
            .find(|(k, _)| k.eq_ignore_ascii_case("plugin"))
            .map(|(_, v)| v.into_owned())
    });

    let id = format!("ss|{}|{}|{}|{}", host, port, method, password);

    Some(ProxyNode {
        id,
        raw_uri: without_frag.to_string(),
        protocol: Protocol::Shadowsocks,
        host,
        port,
        sni: None,
        ws_host: None,
        security: Some("none".to_string()),
        transport: Some("tcp".to_string()),
        original_remark: decode_remark(frag),
        params: NodeParams::Shadowsocks {
            method,
            password,
            plugin,
        },
    })
}

fn parse_hysteria2(uri: &str) -> Option<ProxyNode> {
    // Normalize scheme to hy2://
    let normalized = if uri.to_ascii_lowercase().starts_with("hysteria2://") {
        format!("hy2://{}", &uri[12..])
    } else {
        uri.to_string()
    };

    let parsed = Url::parse(&normalized).ok()?;
    let host = clean_host(parsed.host_str()?);
    let port = parsed.port().unwrap_or(443);
    if host.is_empty() || port == 0 {
        return None;
    }

    let password = match (parsed.username(), parsed.password()) {
        (u, Some(p)) if !u.is_empty() => format!(
            "{}:{}",
            percent_decode_str(u).decode_utf8_lossy(),
            percent_decode_str(p).decode_utf8_lossy()
        ),
        (u, _) => percent_decode_str(u).decode_utf8_lossy().to_string(),
    };
    if password.is_empty() {
        return None;
    }

    let q = query_map(&parsed);
    let sni = q
        .get("sni")
        .or_else(|| q.get("peer"))
        .map(|s| clean_host(s))
        .filter(|s| !s.is_empty());
    let obfs = q.get("obfs").cloned();
    let obfs_password = q.get("obfs-password").cloned();
    let pin_sha256 = q.get("pinsha256").cloned();
    let allow_insecure = parse_bool_flag(q.get("insecure").or_else(|| q.get("allowinsecure")));

    let raw_uri = strip_fragment(&normalized);
    let id = format!(
        "hy2|{}|{}|{}|{}",
        host,
        port,
        password,
        sni.as_deref().unwrap_or("")
    );

    Some(ProxyNode {
        id,
        raw_uri,
        protocol: Protocol::Hysteria2,
        host,
        port,
        sni,
        ws_host: None,
        security: Some("tls".to_string()),
        transport: Some("quic".to_string()),
        original_remark: decode_remark(parsed.fragment()),
        params: NodeParams::Hysteria2 {
            password,
            obfs,
            obfs_password,
            pin_sha256,
            allow_insecure,
        },
    })
}

fn split_host_port(input: &str) -> Option<(String, u16)> {
    let trimmed = input.trim().trim_end_matches('/');
    if trimmed.starts_with('[') {
        let end = trimmed.find(']')?;
        let host = clean_host(&trimmed[1..end]);
        let rest = trimmed.get(end + 1..)?;
        let port = rest.strip_prefix(':')?.parse::<u16>().ok()?;
        return Some((host, port));
    }
    let (host_raw, port_raw) = trimmed.rsplit_once(':')?;
    let host = clean_host(host_raw);
    let port = port_raw.parse::<u16>().ok()?;
    Some((host, port))
}

pub fn build_tagged_uri(raw_uri: &str, protocol: Protocol, tag: &str) -> String {
    if protocol == Protocol::Vmess {
        if let Some(b64_part) = raw_uri.get(8..).and_then(|s| s.split('#').next()) {
            if let Some(decoded) = try_decode_base64_str(b64_part) {
                if let Ok(mut v) = serde_json::from_str::<Value>(&decoded) {
                    if let Some(obj) = v.as_object_mut() {
                        obj.insert("ps".to_string(), Value::String(tag.to_string()));
                        if let Ok(serialized) = serde_json::to_string(&v) {
                            return format!("vmess://{}", STANDARD.encode(serialized.as_bytes()));
                        }
                    }
                }
            }
        }
    }

    let base = strip_fragment(raw_uri);
    let encoded_tag = utf8_percent_encode(tag, FRAGMENT_ENCODE_SET).to_string();
    format!("{}#{}", base, encoded_tag)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_vless_reality_and_deduplicates_by_canonical_id() {
        let u1 = "vless://11111111-2222-3333-4444-555555555555@1.2.3.4:443?security=reality&sni=vk.com&pbk=abc123&sid=01ab&fp=chrome&type=tcp#TagOne";
        let u2 = "vless://11111111-2222-3333-4444-555555555555@1.2.3.4:443?security=reality&sni=vk.com&pbk=abc123&sid=01ab&fp=chrome&type=tcp#TagTwo";
        let payload = format!("{}\n{}", u1, u2);
        let nodes = extract_unique_nodes(&payload);
        assert_eq!(nodes.len(), 1);
        assert!(nodes[0].is_reality());
        assert_eq!(nodes[0].sni.as_deref(), Some("vk.com"));
        assert_eq!(nodes[0].port, 443);
    }

    #[test]
    fn decodes_base64_subscription() {
        let plain = "trojan://secretpass@example.net:443?security=tls&sni=ya.ru#MyNode\nhy2://authpass@hy.example.net:8443?sni=ozon.ru#HyNode";
        let b64 = STANDARD.encode(plain);
        let nodes = extract_unique_nodes(&b64);
        assert_eq!(nodes.len(), 2);
        assert_eq!(nodes[0].protocol, Protocol::Trojan);
        assert_eq!(nodes[1].protocol, Protocol::Hysteria2);
    }

    #[test]
    fn tags_vmess_ps_field() {
        let vmess_json = r#"{"v":"2","ps":"old","add":"5.6.7.8","port":"443","id":"uuid-1","aid":"0","net":"ws","type":"none","host":"yandex.ru","path":"/ws","tls":"tls","sni":"yandex.ru"}"#;
        let uri = format!("vmess://{}", STANDARD.encode(vmess_json));
        let tagged = build_tagged_uri(&uri, Protocol::Vmess, "[DE] 42ms | 98% up | sni:yandex.ru");
        let parsed = parse_uri(&tagged).expect("tagged vmess parses");
        assert_eq!(
            parsed.original_remark.as_deref(),
            Some("[DE] 42ms | 98% up | sni:yandex.ru")
        );
    }

    #[test]
    fn parses_html_escaped_telegram_vless_links() {
        let html = r#"<div class="tgme_widget_message_text"><code>vless://11111111-2222-3333-4444-555555555555@9.8.7.6:443?security=reality&amp;sni=vk.com&amp;pbk=xyz&amp;type=tcp#TGNode</code></div>"#;
        let nodes = extract_unique_nodes(html);
        assert_eq!(nodes.len(), 1);
        assert!(nodes[0].is_reality());
        assert_eq!(nodes[0].sni.as_deref(), Some("vk.com"));
        assert_eq!(nodes[0].host, "9.8.7.6");
    }
}
