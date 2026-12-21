use crate::io_files::normalize_domain;
use crate::models::{Protocol, ProxyNode};

pub fn matches_domain_whitelist(candidate: &str, whitelist: &[String]) -> bool {
    let norm = normalize_domain(candidate);
    if norm.is_empty() {
        return false;
    }
    whitelist.iter().any(|allowed| {
        let a = allowed.as_str();
        norm == a || (norm.len() > a.len() && norm.ends_with(a) && norm.as_bytes()[norm.len() - a.len() - 1] == b'.')
    })
}

pub fn has_whitelist_capable_transport(node: &ProxyNode) -> bool {
    // Primary target: VLESS + Reality
    if node.is_reality() {
        return true;
    }

    let sec = node
        .security
        .as_deref()
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    let transport = node
        .transport
        .as_deref()
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_else(|| "tcp".to_string());

    match node.protocol {
        Protocol::Vless => {
            matches!(sec.as_str(), "reality" | "tls" | "xtls")
                && matches!(
                    transport.as_str(),
                    "tcp" | "raw" | "grpc" | "ws" | "xhttp" | "splithttp" | "httpupgrade" | "h2" | "http"
                )
        }
        Protocol::Trojan => {
            sec != "none"
                && matches!(
                    transport.as_str(),
                    "tcp" | "grpc" | "ws" | "xhttp" | "httpupgrade" | "h2"
                )
        }
        Protocol::Vmess => {
            sec == "tls"
                && matches!(
                    transport.as_str(),
                    "ws" | "grpc" | "xhttp" | "httpupgrade" | "h2" | "tcp"
                )
        }
        Protocol::Hysteria2 => node.sni.is_some(),
        Protocol::Shadowsocks => false,
    }
}

pub fn matches_whitelist_policy(node: &ProxyNode, sni_whitelist: &[String]) -> bool {
    if !has_whitelist_capable_transport(node) {
        return false;
    }

    if sni_whitelist.is_empty() {
        return true;
    }

    let sni_match = node
        .sni
        .as_deref()
        .map(|s| matches_domain_whitelist(s, sni_whitelist))
        .unwrap_or(false);
    let host_match = node
        .ws_host
        .as_deref()
        .map(|h| matches_domain_whitelist(h, sni_whitelist))
        .unwrap_or(false);

    sni_match || host_match
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse_uri;

    #[test]
    fn subdomain_matching_works() {
        let wl = vec!["vk.com".to_string(), "yandex.ru".to_string()];
        assert!(matches_domain_whitelist("vk.com", &wl));
        assert!(matches_domain_whitelist("api.vk.com", &wl));
        assert!(matches_domain_whitelist("sub.avatars.yandex.ru", &wl));
        assert!(!matches_domain_whitelist("evilvk.com", &wl));
        assert!(!matches_domain_whitelist("example.com", &wl));
    }

    #[test]
    fn reality_node_filtered_by_sni_whitelist() {
        let wl = vec!["vk.com".to_string(), "ozon.ru".to_string()];
        let good = parse_uri("vless://uuid@1.2.3.4:443?security=reality&sni=api.vk.com&pbk=aaa&type=tcp").unwrap();
        let bad = parse_uri("vless://uuid@1.2.3.4:443?security=reality&sni=microsoft.com&pbk=aaa&type=tcp").unwrap();
        assert!(matches_whitelist_policy(&good, &wl));
        assert!(!matches_whitelist_policy(&bad, &wl));
    }
}
