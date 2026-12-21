use crate::events::{LogLevel, SharedSink};
use maxminddb::{path, Reader};
use std::collections::HashMap;
use std::net::IpAddr;
use std::path::Path;
use std::time::Duration;
use tokio::net::lookup_host;
use tokio::sync::RwLock;

pub struct GeoIpResolver {
    reader: Option<Reader<Vec<u8>>>,
    dns_cache: RwLock<HashMap<String, Option<IpAddr>>>,
}

impl GeoIpResolver {
    pub fn load(db_path: &Path, sink: &SharedSink) -> Self {
        if !db_path.exists() {
            sink.log(
                LogLevel::Info,
                "geoip",
                format!(
                    "Файл {} не найден — страна узлов будет помечена как XX",
                    db_path.display()
                ),
            );
            return Self {
                reader: None,
                dns_cache: RwLock::new(HashMap::new()),
            };
        }

        match Reader::open_readfile(db_path) {
            Ok(reader) => {
                sink.log(
                    LogLevel::Success,
                    "geoip",
                    format!("Загружена база GeoIP: {}", db_path.display()),
                );
                Self {
                    reader: Some(reader),
                    dns_cache: RwLock::new(HashMap::new()),
                }
            }
            Err(e) => {
                sink.log(
                    LogLevel::Warn,
                    "geoip",
                    format!("Ошибка чтения GeoIP ({}): {}", db_path.display(), e),
                );
                Self {
                    reader: None,
                    dns_cache: RwLock::new(HashMap::new()),
                }
            }
        }
    }

    pub fn is_loaded(&self) -> bool {
        self.reader.is_some()
    }

    pub async fn resolve_country(&self, host: &str) -> String {
        let Some(reader) = self.reader.as_ref() else {
            return "XX".to_string();
        };

        let ip = match host.parse::<IpAddr>() {
            Ok(ip) => Some(ip),
            Err(_) => self.resolve_dns_cached(host).await,
        };

        let Some(ip) = ip else {
            return "XX".to_string();
        };

        let Ok(lookup) = reader.lookup(ip) else {
            return "XX".to_string();
        };

        let iso: Option<&str> = lookup
            .decode_path(&path!["country", "iso_code"])
            .ok()
            .flatten()
            .or_else(|| {
                lookup
                    .decode_path(&path!["registered_country", "iso_code"])
                    .ok()
                    .flatten()
            });

        iso.map(|s| s.to_ascii_uppercase())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "XX".to_string())
    }

    async fn resolve_dns_cached(&self, host: &str) -> Option<IpAddr> {
        {
            let cache = self.dns_cache.read().await;
            if let Some(cached) = cache.get(host) {
                return *cached;
            }
        }

        let resolved = tokio::time::timeout(Duration::from_secs(2), lookup_host((host, 443)))
            .await
            .ok()
            .and_then(|res| res.ok())
            .and_then(|mut iter| iter.next())
            .map(|addr| addr.ip());

        let mut cache = self.dns_cache.write().await;
        cache.insert(host.to_string(), resolved);
        resolved
    }
}
