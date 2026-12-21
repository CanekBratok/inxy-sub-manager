use anyhow::Result;
use inxy_sub_core::io_files::write_atomic;
use inxy_sub_core::models::{LlmConfig, RunConfig, TelegramConfig};
use serde::{Deserialize, Serialize};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub work_dir: String,
    pub llm_api_key: String,
    pub llm_base_url: String,
    pub llm_model: String,
    pub github_token: String,
    pub tg_bot_token: String,
    pub tg_chat_id: String,
    pub alert_threshold: usize,
    pub top_limit: usize,
    pub max_fails: u32,
    pub whitelist_enabled: bool,
    pub vless_only: bool,
    pub real_check_enabled: bool,
    pub stage1_concurrency: usize,
    pub stage2_concurrency: usize,
    pub geoip_path: String,
    pub xray_bin: String,
    pub singbox_bin: String,
    pub auto_check_enabled: bool,
    pub auto_check_interval_mins: u64,
    pub minimize_to_tray: bool,
    pub github_repo: String,
    pub github_branch: String,
}

impl Default for AppSettings {
    fn default() -> Self {
        let work_dir = detect_default_work_dir();
        let _ = dotenvy::from_path(work_dir.join(".env"));
        let _ = dotenvy::dotenv();

        Self {
            work_dir: work_dir.to_string_lossy().to_string(),
            llm_api_key: env::var("LLM_API_KEY").unwrap_or_default(),
            llm_base_url: env::var("LLM_BASE_URL")
                .ok()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "https://ai.ghostly.su/v1".to_string()),
            llm_model: env::var("LLM_MODEL")
                .ok()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "gpt-6.1-sol".to_string()),
            github_token: env::var("GITHUB_TOKEN").unwrap_or_default(),
            tg_bot_token: env::var("TG_BOT_TOKEN").unwrap_or_default(),
            tg_chat_id: env::var("TG_CHAT_ID").unwrap_or_default(),
            alert_threshold: 5,
            top_limit: 50,
            max_fails: 3,
            whitelist_enabled: true,
            vless_only: true,
            real_check_enabled: true,
            stage1_concurrency: 75,
            stage2_concurrency: 12,
            geoip_path: env::var("GEOIP_DB_PATH")
                .ok()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "GeoLite2-Country.mmdb".to_string()),
            xray_bin: String::new(),
            singbox_bin: String::new(),
            auto_check_enabled: false,
            auto_check_interval_mins: 30,
            minimize_to_tray: true,
            github_repo: String::new(),
            github_branch: "sub".to_string(),
        }
    }
}

impl AppSettings {
    pub fn work_dir_path(&self) -> PathBuf {
        let p = PathBuf::from(self.work_dir.trim());
        if p.as_os_str().is_empty() {
            detect_default_work_dir()
        } else {
            p
        }
    }

    pub fn settings_file_path(&self) -> PathBuf {
        self.work_dir_path().join("app_settings.json")
    }

    pub fn resolve_geoip_path(&self) -> PathBuf {
        let p = PathBuf::from(self.geoip_path.trim());
        if p.is_absolute() {
            p
        } else {
            self.work_dir_path().join(p)
        }
    }

    pub fn to_run_config(&self) -> RunConfig {
        let wd = self.work_dir_path();
        RunConfig {
            sources_path: wd.join("sources.txt"),
            whitelist_path: wd.join("sni_whitelist.txt"),
            state_path: wd.join("state.json"),
            geoip_path: self.resolve_geoip_path(),
            output_dir: wd.clone(),
            work_dir: wd,
            whitelist_enabled: self.whitelist_enabled,
            vless_only: self.vless_only,
            real_check_enabled: self.real_check_enabled,
            top_limit: self.top_limit,
            max_fails: self.max_fails.max(1),
            stage1_concurrency: self.stage1_concurrency.clamp(10, 200),
            stage2_concurrency: self.stage2_concurrency.clamp(1, 32),
            fetch_timeout_secs: 10,
            stage1_timeout_ms: 2500,
            stage2_timeout_ms: 4500,
            xray_bin: non_empty(&self.xray_bin),
            singbox_bin: non_empty(&self.singbox_bin),
            telegram: TelegramConfig {
                bot_token: self.tg_bot_token.clone(),
                chat_id: self.tg_chat_id.clone(),
                alert_threshold: self.alert_threshold,
            },
        }
    }

    pub fn to_llm_config(&self) -> LlmConfig {
        LlmConfig {
            api_key: self.llm_api_key.clone(),
            base_url: if self.llm_base_url.trim().is_empty() {
                "https://ai.ghostly.su/v1".to_string()
            } else {
                self.llm_base_url.clone()
            },
            model: if self.llm_model.trim().is_empty() {
                "gpt-6.1-sol".to_string()
            } else {
                self.llm_model.clone()
            },
            github_token: non_empty(&self.github_token),
        }
    }

    pub fn inxy_raw_url(&self) -> Option<String> {
        let repo = self
            .github_repo
            .trim()
            .trim_start_matches("https://github.com/")
            .trim_start_matches("http://github.com/")
            .trim_matches('/');
        if repo.is_empty() || !repo.contains('/') {
            return None;
        }
        let branch = if self.github_branch.trim().is_empty() {
            "sub"
        } else {
            self.github_branch.trim()
        };
        Some(format!(
            "https://raw.githubusercontent.com/{}/{}/sub_b64.txt",
            repo, branch
        ))
    }
}

fn non_empty(s: &str) -> Option<String> {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

pub fn detect_default_work_dir() -> PathBuf {
    let mut candidates = Vec::new();
    if let Ok(cwd) = env::current_dir() {
        let mut cur = Some(cwd.as_path());
        for _ in 0..5 {
            if let Some(dir) = cur {
                candidates.push(dir.to_path_buf());
                cur = dir.parent();
            }
        }
    }
    if let Ok(exe) = env::current_exe() {
        let mut cur = exe.parent();
        for _ in 0..5 {
            if let Some(dir) = cur {
                candidates.push(dir.to_path_buf());
                cur = dir.parent();
            }
        }
    }

    for dir in &candidates {
        if dir.join("sources.txt").exists() || dir.join("sni_whitelist.txt").exists() {
            return dir.clone();
        }
    }

    env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

pub fn load_or_default_settings() -> AppSettings {
    let defaults = AppSettings::default();
    let path = defaults.settings_file_path();
    if !path.exists() {
        return defaults;
    }
    match fs::read_to_string(&path) {
        Ok(content) => {
            let mut loaded: AppSettings = serde_json::from_str(&content).unwrap_or(defaults.clone());
            // Hydrate empty secrets from .env if user hasn't saved them in JSON yet
            if loaded.llm_api_key.trim().is_empty() && !defaults.llm_api_key.is_empty() {
                loaded.llm_api_key = defaults.llm_api_key;
            }
            if loaded.llm_base_url.trim().is_empty() {
                loaded.llm_base_url = defaults.llm_base_url;
            }
            if loaded.llm_model.trim().is_empty() {
                loaded.llm_model = defaults.llm_model;
            }
            if loaded.work_dir.trim().is_empty() || !Path::new(&loaded.work_dir).exists() {
                loaded.work_dir = defaults.work_dir;
            }
            loaded
        }
        Err(_) => defaults,
    }
}

pub fn persist_settings(settings: &AppSettings) -> Result<()> {
    let path = settings.settings_file_path();
    let json = serde_json::to_string_pretty(settings)?;
    write_atomic(&path, &json)
}
