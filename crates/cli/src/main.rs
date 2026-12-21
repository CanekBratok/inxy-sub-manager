use anyhow::Result;
use chrono::Utc;
use clap::Parser;
use inxy_sub_core::discovery::discover_and_sync_sources;
use inxy_sub_core::events::{SharedSink, TracingEventSink};
use inxy_sub_core::models::{LlmConfig, RunConfig, TelegramConfig};
use inxy_sub_core::pipeline::run_pipeline;
use inxy_sub_core::state::{load_state, save_state};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tracing_subscriber::EnvFilter;

#[derive(Parser, Debug)]
#[command(
    name = "inxy-sub",
    version,
    about = "Агрегатор и чекер бесплатных прокси/VPN (VLESS Reality, Xray, SS, Trojan, Hysteria2) с обходом белых списков для INXY"
)]
struct Cli {
    /// Рабочая директория с sources.txt, sni_whitelist.txt, state.json и выходными подписками
    #[arg(long, default_value = ".")]
    work_dir: PathBuf,

    /// Путь к файлу источников (по умолчанию <work_dir>/sources.txt)
    #[arg(long)]
    sources: Option<PathBuf>,

    /// Путь к файлу белых списков SNI (по умолчанию <work_dir>/sni_whitelist.txt)
    #[arg(long)]
    whitelist_file: Option<PathBuf>,

    /// Путь к state.json (по умолчанию <work_dir>/state.json)
    #[arg(long)]
    state: Option<PathBuf>,

    /// Путь к GeoLite2-Country.mmdb
    #[arg(long, env = "GEOIP_DB_PATH")]
    geoip: Option<PathBuf>,

    /// Директория для сохранения sub.txt, sub_b64.txt, sub_reality.txt, sub_all.txt
    #[arg(long)]
    output_dir: Option<PathBuf>,

    /// Включить фильтрацию под белые списки (Reality / подходящие транспорты + sni_whitelist.txt)
    #[arg(long)]
    whitelist: bool,

    /// Искать и проверять только протокол VLESS (игнорировать VMess/SS/Trojan/HY2)
    #[arg(long)]
    vless_only: bool,

    /// Включить Этап 2: проверка реального HTTPS-трафика через xray или sing-box
    #[arg(long)]
    real_check: bool,

    /// Режим автопоиска новых источников через GitHub Search API + LLM
    #[arg(long)]
    discover_sources: bool,

    /// После --discover-sources сразу запустить основной сбор и проверку
    #[arg(long)]
    discover_and_run: bool,

    /// Не удалять мёртвые существующие ссылки при --discover-sources
    #[arg(long)]
    no_prune_dead: bool,

    /// Максимум узлов в итоговых подписках sub.txt / sub_b64.txt / sub_reality.txt
    #[arg(long, default_value_t = 50)]
    top: usize,

    /// Кол-во неудач подряд для удаления ранее рабочего узла из state.json (карантин)
    #[arg(long, default_value_t = 3)]
    max_fails: u32,

    /// Параллелизм Этапа 1 (TCP/TLS), рекомендуется 50-100
    #[arg(long, default_value_t = 75)]
    stage1_concurrency: usize,

    /// Параллелизм Этапа 2 (локальные процессы xray/sing-box)
    #[arg(long, default_value_t = 12)]
    stage2_concurrency: usize,

    /// Таймаут скачивания одного источника (сек)
    #[arg(long, default_value_t = 10)]
    fetch_timeout: u64,

    /// Таймаут Этапа 1 TCP/TLS (мс)
    #[arg(long, default_value_t = 2500)]
    stage1_timeout_ms: u64,

    /// Таймаут Этапа 2 HTTP generate_204 (мс)
    #[arg(long, default_value_t = 4500)]
    stage2_timeout_ms: u64,

    /// Явный путь к бинарнику xray
    #[arg(long)]
    xray_bin: Option<String>,

    /// Явный путь к бинарнику sing-box
    #[arg(long)]
    singbox_bin: Option<String>,

    /// Порог живых узлов для отправки Telegram-алерта
    #[arg(long, default_value_t = 5)]
    alert_threshold: usize,

    /// OpenAI-compatible LLM API ключ
    #[arg(long, env = "LLM_API_KEY", default_value = "")]
    llm_api_key: String,

    /// Base URL OpenAI-compatible LLM API
    #[arg(long, env = "LLM_BASE_URL", default_value = "https://ai.ghostly.su/v1")]
    llm_base_url: String,

    /// Модель LLM
    #[arg(long, env = "LLM_MODEL", default_value = "gpt-6.1-sol")]
    llm_model: String,

    /// GitHub Token для повышенных лимитов GitHub Search API
    #[arg(long, env = "GITHUB_TOKEN")]
    github_token: Option<String>,

    /// Telegram Bot Token для алертов
    #[arg(long, env = "TG_BOT_TOKEN", default_value = "")]
    tg_bot_token: String,

    /// Telegram Chat ID для алертов
    #[arg(long, env = "TG_CHAT_ID", default_value = "")]
    tg_chat_id: String,

    /// Подробные логи (включая каждый отсеянный узел)
    #[arg(short, long)]
    verbose: bool,
}

#[tokio::main]
async fn main() -> Result<()> {
    let _ = dotenvy::dotenv();
    let cli = Cli::parse();

    let default_level = if cli.verbose { "debug" } else { "info" };
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new(format!("inxy_sub_core={0},inxy_sub={0},warn", default_level)));

    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .init();

    let sink: SharedSink = Arc::new(TracingEventSink);

    let sources_path = cli
        .sources
        .unwrap_or_else(|| cli.work_dir.join("sources.txt"));
    let whitelist_path = cli
        .whitelist_file
        .unwrap_or_else(|| cli.work_dir.join("sni_whitelist.txt"));
    let state_path = cli
        .state
        .unwrap_or_else(|| cli.work_dir.join("state.json"));
    let geoip_path = cli
        .geoip
        .unwrap_or_else(|| cli.work_dir.join("GeoLite2-Country.mmdb"));
    let output_dir = cli.output_dir.unwrap_or_else(|| cli.work_dir.clone());

    if cli.discover_sources || cli.discover_and_run {
        let llm_cfg = LlmConfig {
            api_key: cli.llm_api_key.clone(),
            base_url: cli.llm_base_url.clone(),
            model: cli.llm_model.clone(),
            github_token: cli.github_token.clone(),
        };

        let report =
            discover_and_sync_sources(&sources_path, &llm_cfg, !cli.no_prune_dead, &sink).await?;

        if let Ok(mut state) = load_state(&state_path) {
            state.last_discovery = Some(Utc::now());
            state.total_sources = report.total_sources_after;
            let _ = save_state(&state_path, &state);
        }

        tracing::info!(
            "Автопоиск завершён: репозиториев={}, LLM={}, добавлено={}, удалено мёртвых={}, всего источников={}",
            report.github_repos_scanned,
            report.llm_used,
            report.added_urls.len(),
            report.removed_dead_urls.len(),
            report.total_sources_after
        );

        if !cli.discover_and_run {
            return Ok(());
        }
    }

    let run_cfg = RunConfig {
        work_dir: cli.work_dir,
        sources_path,
        whitelist_path,
        state_path,
        geoip_path,
        output_dir,
        whitelist_enabled: cli.whitelist,
        vless_only: cli.vless_only,
        real_check_enabled: cli.real_check,
        top_limit: cli.top,
        max_fails: cli.max_fails,
        stage1_concurrency: cli.stage1_concurrency,
        stage2_concurrency: cli.stage2_concurrency,
        fetch_timeout_secs: cli.fetch_timeout,
        stage1_timeout_ms: cli.stage1_timeout_ms,
        stage2_timeout_ms: cli.stage2_timeout_ms,
        xray_bin: cli.xray_bin,
        singbox_bin: cli.singbox_bin,
        telegram: TelegramConfig {
            bot_token: cli.tg_bot_token,
            chat_id: cli.tg_chat_id,
            alert_threshold: cli.alert_threshold,
        },
    };

    let cancel = Arc::new(AtomicBool::new(false));
    let cancel_signal = cancel.clone();
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            tracing::warn!("Получен сигнал Ctrl+C, останавливаем проверку...");
            cancel_signal.store(true, Ordering::Relaxed);
        }
    });

    let report = run_pipeline(&run_cfg, sink, cancel).await?;
    tracing::info!(
        "Итог: живых={} | карантин={} | sub.txt={} | sub_reality.txt={} | ср. пинг={}мс | время={:.1}с",
        report.stats.active_alive,
        report.stats.quarantined_count,
        report.stats.exported_top,
        report.stats.exported_reality,
        report
            .stats
            .avg_latency_ms
            .map(|v| v.to_string())
            .unwrap_or_else(|| "-".to_string()),
        report.stats.duration_secs
    );

    Ok(())
}
