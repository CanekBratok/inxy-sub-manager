use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Protocol {
    Vless,
    Vmess,
    Shadowsocks,
    Trojan,
    Hysteria2,
}

impl Protocol {
    pub fn as_str(&self) -> &'static str {
        match self {
            Protocol::Vless => "vless",
            Protocol::Vmess => "vmess",
            Protocol::Shadowsocks => "ss",
            Protocol::Trojan => "trojan",
            Protocol::Hysteria2 => "hy2",
        }
    }
}

impl fmt::Display for Protocol {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "proto", rename_all = "lowercase")]
pub enum NodeParams {
    Vless {
        uuid: String,
        encryption: String,
        flow: Option<String>,
        pbk: Option<String>,
        sid: Option<String>,
        spx: Option<String>,
        fp: Option<String>,
        path: Option<String>,
        service_name: Option<String>,
        alpn: Vec<String>,
        allow_insecure: bool,
        header_type: Option<String>,
        mode: Option<String>,
    },
    Vmess {
        uuid: String,
        alter_id: u16,
        cipher: String,
        path: Option<String>,
        fp: Option<String>,
        alpn: Vec<String>,
        allow_insecure: bool,
        header_type: Option<String>,
    },
    Trojan {
        password: String,
        fp: Option<String>,
        path: Option<String>,
        service_name: Option<String>,
        alpn: Vec<String>,
        allow_insecure: bool,
    },
    Shadowsocks {
        method: String,
        password: String,
        plugin: Option<String>,
    },
    Hysteria2 {
        password: String,
        obfs: Option<String>,
        obfs_password: Option<String>,
        pin_sha256: Option<String>,
        allow_insecure: bool,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProxyNode {
    pub id: String,
    pub raw_uri: String,
    pub protocol: Protocol,
    pub host: String,
    pub port: u16,
    pub sni: Option<String>,
    pub ws_host: Option<String>,
    pub security: Option<String>,
    pub transport: Option<String>,
    pub original_remark: Option<String>,
    pub params: NodeParams,
}

impl ProxyNode {
    pub fn is_reality(&self) -> bool {
        self.protocol == Protocol::Vless
            && self
                .security
                .as_deref()
                .map(|s| s.eq_ignore_ascii_case("reality"))
                .unwrap_or(false)
    }

    pub fn uses_tls(&self) -> bool {
        match self.protocol {
            Protocol::Trojan => !matches!(self.security.as_deref(), Some("none")),
            Protocol::Vless | Protocol::Vmess => matches!(
                self.security.as_deref().map(|s| s.to_ascii_lowercase()).as_deref(),
                Some("tls") | Some("reality") | Some("xtls")
            ),
            Protocol::Hysteria2 => true,
            Protocol::Shadowsocks => false,
        }
    }

    pub fn effective_sni(&self) -> Option<&str> {
        self.sni
            .as_deref()
            .filter(|s| !s.is_empty())
            .or_else(|| self.ws_host.as_deref().filter(|s| !s.is_empty()))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NodeRecord {
    pub id: String,
    pub raw_uri: String,
    pub protocol: Protocol,
    pub host: String,
    pub port: u16,
    pub sni: Option<String>,
    pub ws_host: Option<String>,
    pub security: Option<String>,
    pub transport: Option<String>,
    pub success_count: u64,
    pub total_checks: u64,
    pub consecutive_failures: u32,
    pub last_latency_ms: Option<u64>,
    pub avg_latency_ms: Option<u64>,
    pub country: String,
    pub quarantined: bool,
    #[serde(default)]
    pub manual_quarantine: bool,
    pub first_seen: DateTime<Utc>,
    pub last_seen: DateTime<Utc>,
    pub last_checked: DateTime<Utc>,
    #[serde(default)]
    pub last_check_real: bool,
}

impl NodeRecord {
    pub fn uptime_percent(&self) -> f64 {
        if self.total_checks == 0 {
            return 0.0;
        }
        (self.success_count as f64 / self.total_checks as f64) * 100.0
    }

    pub fn is_reality(&self) -> bool {
        self.protocol == Protocol::Vless
            && self
                .security
                .as_deref()
                .map(|s| s.eq_ignore_ascii_case("reality"))
                .unwrap_or(false)
    }

    pub fn effective_sni(&self) -> Option<&str> {
        self.sni
            .as_deref()
            .filter(|s| !s.is_empty())
            .or_else(|| self.ws_host.as_deref().filter(|s| !s.is_empty()))
    }

    pub fn display_tag(&self) -> String {
        let country = if self.country.is_empty() {
            "XX"
        } else {
            self.country.as_str()
        };
        let latency = self
            .last_latency_ms
            .or(self.avg_latency_ms)
            .map(|ms| format!("{}ms", ms))
            .unwrap_or_else(|| "?".to_string());
        let uptime = self.uptime_percent().round() as u64;
        if let Some(sni) = self.effective_sni() {
            format!("[{}] {} | {}% up | sni:{}", country, latency, uptime, sni)
        } else {
            format!("[{}] {} | {}% up", country, latency, uptime)
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RunStats {
    pub sources_total: usize,
    pub sources_ok: usize,
    pub raw_extracted: usize,
    pub unique_candidates: usize,
    pub after_whitelist: usize,
    pub stage1_passed: usize,
    pub stage2_passed: usize,
    pub active_alive: usize,
    pub quarantined_count: usize,
    pub exported_top: usize,
    pub exported_reality: usize,
    pub exported_all: usize,
    pub avg_latency_ms: Option<u64>,
    pub avg_uptime_pct: f64,
    pub duration_secs: f64,
    pub real_check_used: bool,
    pub real_check_engine: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StateFile {
    pub version: u32,
    pub last_updated: Option<DateTime<Utc>>,
    pub last_discovery: Option<DateTime<Utc>>,
    pub total_sources: usize,
    #[serde(default)]
    pub last_run_stats: RunStats,
    pub nodes: HashMap<String, NodeRecord>,
}

impl Default for StateFile {
    fn default() -> Self {
        Self {
            version: 1,
            last_updated: None,
            last_discovery: None,
            total_sources: 0,
            last_run_stats: RunStats::default(),
            nodes: HashMap::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LlmConfig {
    pub api_key: String,
    pub base_url: String,
    pub model: String,
    pub github_token: Option<String>,
}

impl Default for LlmConfig {
    fn default() -> Self {
        Self {
            api_key: String::new(),
            base_url: "https://ai.ghostly.su/v1".to_string(),
            model: "gpt-6.1-sol".to_string(),
            github_token: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TelegramConfig {
    pub bot_token: String,
    pub chat_id: String,
    pub alert_threshold: usize,
}

impl Default for TelegramConfig {
    fn default() -> Self {
        Self {
            bot_token: String::new(),
            chat_id: String::new(),
            alert_threshold: 5,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunConfig {
    pub work_dir: PathBuf,
    pub sources_path: PathBuf,
    pub whitelist_path: PathBuf,
    pub state_path: PathBuf,
    pub geoip_path: PathBuf,
    pub output_dir: PathBuf,
    pub whitelist_enabled: bool,
    #[serde(default)]
    pub vless_only: bool,
    pub real_check_enabled: bool,
    pub top_limit: usize,
    pub max_fails: u32,
    pub stage1_concurrency: usize,
    pub stage2_concurrency: usize,
    pub fetch_timeout_secs: u64,
    pub stage1_timeout_ms: u64,
    pub stage2_timeout_ms: u64,
    pub xray_bin: Option<String>,
    pub singbox_bin: Option<String>,
    pub telegram: TelegramConfig,
}

impl RunConfig {
    pub fn from_work_dir(work_dir: PathBuf) -> Self {
        Self {
            sources_path: work_dir.join("sources.txt"),
            whitelist_path: work_dir.join("sni_whitelist.txt"),
            state_path: work_dir.join("state.json"),
            geoip_path: work_dir.join("GeoLite2-Country.mmdb"),
            output_dir: work_dir.clone(),
            work_dir,
            whitelist_enabled: true,
            vless_only: false,
            real_check_enabled: false,
            top_limit: 50,
            max_fails: 3,
            stage1_concurrency: 75,
            stage2_concurrency: 12,
            fetch_timeout_secs: 10,
            stage1_timeout_ms: 2500,
            stage2_timeout_ms: 4500,
            xray_bin: None,
            singbox_bin: None,
            telegram: TelegramConfig::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourceCheckResult {
    pub url: String,
    pub ok: bool,
    pub status_code: Option<u16>,
    pub latency_ms: u64,
    pub valid_nodes: usize,
    #[serde(default)]
    pub vless_nodes: usize,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveredSource {
    #[serde(default = "default_platform")]
    pub platform: String,
    pub repo: String,
    pub raw_url: String,
    pub reason: String,
    pub confidence: f32,
    pub verified: bool,
    pub status_code: Option<u16>,
    pub valid_nodes: usize,
    #[serde(default)]
    pub vless_nodes: usize,
    pub already_exists: bool,
    pub error: Option<String>,
}

fn default_platform() -> String {
    "github".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveryReport {
    pub github_repos_scanned: usize,
    pub llm_used: bool,
    pub candidates: Vec<DiscoveredSource>,
    pub added_urls: Vec<String>,
    pub removed_dead_urls: Vec<String>,
    pub total_sources_after: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SingleCheckResult {
    pub node_id: String,
    pub stage1_ok: bool,
    pub stage2_ok: Option<bool>,
    pub latency_ms: Option<u64>,
    pub engine: Option<String>,
    pub error: Option<String>,
    pub updated_record: Option<NodeRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PipelineReport {
    pub stats: RunStats,
    pub cancelled: bool,
    pub telegram_alert_sent: bool,
    pub sub_path: PathBuf,
    pub sub_b64_path: PathBuf,
    pub sub_reality_path: PathBuf,
    pub sub_all_path: PathBuf,
}
