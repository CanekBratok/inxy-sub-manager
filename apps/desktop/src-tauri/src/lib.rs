mod settings;

use chrono::{DateTime, Utc};
use futures::stream::{self, StreamExt};
use inxy_sub_core::discovery::{discover_candidates, fetch_llm_models};
use inxy_sub_core::events::{EventSink, LogEvent, LogLevel, PipelineEvent, SharedSink};
use inxy_sub_core::fetcher::{build_http_client, check_source_url};
use inxy_sub_core::io_files::{read_lines_clean, read_whitelist, write_sources, write_whitelist};
use inxy_sub_core::models::{
    DiscoveredSource, NodeRecord, PipelineReport, Protocol, RunStats, SingleCheckResult,
    SourceCheckResult,
};
use inxy_sub_core::parser::build_tagged_uri;
use inxy_sub_core::pipeline::{check_single_node_by_id, run_pipeline};
use inxy_sub_core::real_check::DetectedEngines;
use inxy_sub_core::state::{load_state, ranked_records, save_state};
use inxy_sub_core::subscription::export_subscriptions;
use inxy_sub_core::telegram::send_test_alert;
use serde::{Deserialize, Serialize};
use settings::{load_or_default_settings, persist_settings, AppSettings};
use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock as StdRwLock};
use std::time::{Duration, Instant};
use tauri::menu::{MenuBuilder, MenuItemBuilder};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, State, WindowEvent};
use tokio::sync::RwLock;

const MAX_LOG_BUFFER: usize = 600;

struct AppState {
    settings: Arc<RwLock<AppSettings>>,
    is_running: Arc<AtomicBool>,
    cancel_flag: Arc<AtomicBool>,
    logs: Arc<StdRwLock<Vec<LogEvent>>>,
}

struct TauriEventSink {
    app: AppHandle,
    logs: Arc<StdRwLock<Vec<LogEvent>>>,
}

impl EventSink for TauriEventSink {
    fn emit(&self, event: PipelineEvent) {
        match event {
            PipelineEvent::Log(log) => {
                if let Ok(mut buf) = self.logs.write() {
                    buf.push(log.clone());
                    if buf.len() > MAX_LOG_BUFFER {
                        let excess = buf.len() - MAX_LOG_BUFFER;
                        buf.drain(0..excess);
                    }
                }
                let _ = self.app.emit("pipeline-log", &log);
            }
            PipelineEvent::Progress(progress) => {
                let _ = self.app.emit("pipeline-progress", &progress);
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NodeView {
    pub id: String,
    pub raw_uri: String,
    pub tagged_uri: String,
    pub display_tag: String,
    pub protocol: Protocol,
    pub host: String,
    pub port: u16,
    pub sni: Option<String>,
    pub security: Option<String>,
    pub transport: Option<String>,
    pub is_reality: bool,
    pub success_count: u64,
    pub total_checks: u64,
    pub uptime_pct: f64,
    pub consecutive_failures: u32,
    pub last_latency_ms: Option<u64>,
    pub avg_latency_ms: Option<u64>,
    pub country: String,
    pub quarantined: bool,
    pub manual_quarantine: bool,
    pub last_checked: DateTime<Utc>,
    pub last_check_real: bool,
}

impl From<NodeRecord> for NodeView {
    fn from(r: NodeRecord) -> Self {
        let display_tag = r.display_tag();
        let tagged_uri = build_tagged_uri(&r.raw_uri, r.protocol, &display_tag);
        let uptime_pct = (r.uptime_percent() * 10.0).round() / 10.0;
        let is_reality = r.is_reality();
        let effective_sni = r.effective_sni().map(|s| s.to_string());
        Self {
            id: r.id,
            raw_uri: r.raw_uri,
            tagged_uri,
            display_tag,
            protocol: r.protocol,
            host: r.host,
            port: r.port,
            sni: effective_sni,
            security: r.security,
            transport: r.transport,
            is_reality,
            success_count: r.success_count,
            total_checks: r.total_checks,
            uptime_pct,
            consecutive_failures: r.consecutive_failures,
            last_latency_ms: r.last_latency_ms,
            avg_latency_ms: r.avg_latency_ms,
            country: r.country,
            quarantined: r.quarantined,
            manual_quarantine: r.manual_quarantine,
            last_checked: r.last_checked,
            last_check_real: r.last_check_real,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuntimeDiagnostics {
    pub xray_path: Option<String>,
    pub singbox_path: Option<String>,
    pub geoip_loaded: bool,
    pub work_dir: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DashboardSnapshot {
    pub is_running: bool,
    pub last_updated: Option<DateTime<Utc>>,
    pub last_discovery: Option<DateTime<Utc>>,
    pub alive_count: usize,
    pub quarantined_count: usize,
    pub reality_count: usize,
    pub sources_count: usize,
    pub whitelist_count: usize,
    pub avg_latency_ms: Option<u64>,
    pub avg_uptime_pct: f64,
    pub last_run_stats: RunStats,
    pub inxy_url: Option<String>,
    pub sub_b64_available: bool,
    pub diagnostics: RuntimeDiagnostics,
    pub nodes: Vec<NodeView>,
}

fn make_sink(app: &AppHandle, logs: &Arc<StdRwLock<Vec<LogEvent>>>) -> SharedSink {
    Arc::new(TauriEventSink {
        app: app.clone(),
        logs: logs.clone(),
    })
}

async fn execute_pipeline_internal(
    app: AppHandle,
    settings_lock: Arc<RwLock<AppSettings>>,
    is_running: Arc<AtomicBool>,
    cancel_flag: Arc<AtomicBool>,
    logs: Arc<StdRwLock<Vec<LogEvent>>>,
) -> Result<PipelineReport, String> {
    if is_running
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err("Проверка уже выполняется".to_string());
    }
    cancel_flag.store(false, Ordering::SeqCst);

    let cfg = {
        let s = settings_lock.read().await;
        s.to_run_config()
    };

    let sink = make_sink(&app, &logs);
    let result = run_pipeline(&cfg, sink, cancel_flag.clone()).await;
    is_running.store(false, Ordering::SeqCst);
    let _ = app.emit("state-updated", ());

    result.map_err(|e| e.to_string())
}

#[tauri::command]
async fn get_dashboard_state(state: State<'_, AppState>) -> Result<DashboardSnapshot, String> {
    let settings = state.settings.read().await.clone();
    let cfg = settings.to_run_config();
    let st = load_state(&cfg.state_path).unwrap_or_default();
    let sources = read_lines_clean(&cfg.sources_path).unwrap_or_default();
    let whitelist = read_whitelist(&cfg.whitelist_path).unwrap_or_default();
    let engines = DetectedEngines::detect(
        &cfg.work_dir,
        cfg.xray_bin.as_deref(),
        cfg.singbox_bin.as_deref(),
    );

    let ranked = ranked_records(&st);
    let active: Vec<&NodeRecord> = ranked
        .iter()
        .filter(|r| !r.quarantined && !r.manual_quarantine)
        .collect();
    let alive_count = active.len();
    let quarantined_count = ranked.len().saturating_sub(alive_count);
    let reality_count = active.iter().filter(|r| r.is_reality()).count();

    let latencies: Vec<u64> = active
        .iter()
        .filter_map(|r| r.last_latency_ms.or(r.avg_latency_ms))
        .collect();
    let avg_latency_ms = if latencies.is_empty() {
        None
    } else {
        Some(latencies.iter().sum::<u64>() / latencies.len() as u64)
    };
    let avg_uptime_pct = if active.is_empty() {
        0.0
    } else {
        ((active.iter().map(|r| r.uptime_percent()).sum::<f64>() / active.len() as f64) * 10.0)
            .round()
            / 10.0
    };

    let nodes: Vec<NodeView> = ranked.into_iter().map(NodeView::from).collect();

    Ok(DashboardSnapshot {
        is_running: state.is_running.load(Ordering::SeqCst),
        last_updated: st.last_updated,
        last_discovery: st.last_discovery,
        alive_count,
        quarantined_count,
        reality_count,
        sources_count: sources.len(),
        whitelist_count: whitelist.len(),
        avg_latency_ms,
        avg_uptime_pct,
        last_run_stats: st.last_run_stats,
        inxy_url: settings.inxy_raw_url(),
        sub_b64_available: cfg.output_dir.join("sub_b64.txt").exists(),
        diagnostics: RuntimeDiagnostics {
            xray_path: engines.xray.map(|p| p.to_string_lossy().to_string()),
            singbox_path: engines.singbox.map(|p| p.to_string_lossy().to_string()),
            geoip_loaded: cfg.geoip_path.exists(),
            work_dir: cfg.work_dir.to_string_lossy().to_string(),
        },
        nodes,
    })
}

#[tauri::command]
async fn run_full_pipeline(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<PipelineReport, String> {
    execute_pipeline_internal(
        app,
        state.settings.clone(),
        state.is_running.clone(),
        state.cancel_flag.clone(),
        state.logs.clone(),
    )
    .await
}

#[tauri::command]
async fn cancel_pipeline(state: State<'_, AppState>) -> Result<(), String> {
    state.cancel_flag.store(true, Ordering::SeqCst);
    Ok(())
}

#[tauri::command]
async fn check_single_node(
    app: AppHandle,
    state: State<'_, AppState>,
    node_id: String,
) -> Result<SingleCheckResult, String> {
    let cfg = state.settings.read().await.to_run_config();
    let sink = make_sink(&app, &state.logs);
    let res = check_single_node_by_id(&cfg, &node_id, sink)
        .await
        .map_err(|e| e.to_string())?;
    let _ = app.emit("state-updated", ());
    Ok(res)
}

#[tauri::command]
async fn toggle_node_quarantine(
    app: AppHandle,
    state: State<'_, AppState>,
    node_id: String,
) -> Result<bool, String> {
    let cfg = state.settings.read().await.to_run_config();
    let mut st = load_state(&cfg.state_path).map_err(|e| e.to_string())?;
    let rec = st
        .nodes
        .get_mut(&node_id)
        .ok_or_else(|| "Узел не найден".to_string())?;

    let next_quarantine = !(rec.manual_quarantine || rec.quarantined);
    rec.manual_quarantine = next_quarantine;
    rec.quarantined = next_quarantine;
    if !next_quarantine {
        rec.consecutive_failures = 0;
    }

    save_state(&cfg.state_path, &st).map_err(|e| e.to_string())?;
    let _ = export_subscriptions(&st, &cfg.output_dir, cfg.top_limit);
    let sink = make_sink(&app, &state.logs);
    sink.log(
        LogLevel::Info,
        "nodes",
        format!(
            "Узел {} {}",
            node_id,
            if next_quarantine {
                "отправлен в карантин"
            } else {
                "возвращён из карантина"
            }
        ),
    );
    let _ = app.emit("state-updated", ());
    Ok(next_quarantine)
}

#[tauri::command]
async fn delete_node(
    app: AppHandle,
    state: State<'_, AppState>,
    node_id: String,
) -> Result<(), String> {
    let cfg = state.settings.read().await.to_run_config();
    let mut st = load_state(&cfg.state_path).map_err(|e| e.to_string())?;
    if st.nodes.remove(&node_id).is_some() {
        save_state(&cfg.state_path, &st).map_err(|e| e.to_string())?;
        let _ = export_subscriptions(&st, &cfg.output_dir, cfg.top_limit);
        let sink = make_sink(&app, &state.logs);
        sink.log(LogLevel::Info, "nodes", format!("Удалён узел {}", node_id));
        let _ = app.emit("state-updated", ());
    }
    Ok(())
}

#[tauri::command]
async fn get_sources(state: State<'_, AppState>) -> Result<Vec<String>, String> {
    let cfg = state.settings.read().await.to_run_config();
    read_lines_clean(&cfg.sources_path).map_err(|e| e.to_string())
}

#[tauri::command]
async fn save_sources(
    app: AppHandle,
    state: State<'_, AppState>,
    urls: Vec<String>,
) -> Result<Vec<String>, String> {
    let cfg = state.settings.read().await.to_run_config();
    write_sources(&cfg.sources_path, &urls).map_err(|e| e.to_string())?;
    let clean = read_lines_clean(&cfg.sources_path).map_err(|e| e.to_string())?;
    let sink = make_sink(&app, &state.logs);
    sink.log(
        LogLevel::Success,
        "sources",
        format!("Сохранено {} источников в sources.txt", clean.len()),
    );
    let _ = app.emit("state-updated", ());
    Ok(clean)
}

#[tauri::command]
async fn check_single_source(url: String) -> Result<SourceCheckResult, String> {
    let client = build_http_client(10).map_err(|e| e.to_string())?;
    Ok(check_source_url(&client, url.trim()).await)
}

#[tauri::command]
async fn check_all_sources(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Vec<SourceCheckResult>, String> {
    let cfg = state.settings.read().await.to_run_config();
    let urls = read_lines_clean(&cfg.sources_path).map_err(|e| e.to_string())?;
    let client = build_http_client(10).map_err(|e| e.to_string())?;
    let sink = make_sink(&app, &state.logs);
    sink.log(
        LogLevel::Info,
        "sources",
        format!("Проверка живости {} источников...", urls.len()),
    );

    let results: Vec<SourceCheckResult> = stream::iter(urls)
        .map(|u| {
            let c = client.clone();
            async move { check_source_url(&c, &u).await }
        })
        .buffer_unordered(10)
        .collect()
        .await;

    let ok_cnt = results.iter().filter(|r| r.ok).count();
    sink.log(
        LogLevel::Success,
        "sources",
        format!("Живых источников: {}/{}", ok_cnt, results.len()),
    );
    Ok(results)
}

#[tauri::command]
async fn discover_sources_ai(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Vec<DiscoveredSource>, String> {
    let settings = state.settings.read().await.clone();
    let cfg = settings.to_run_config();
    let llm = settings.to_llm_config();
    let sink = make_sink(&app, &state.logs);

    let (_scanned, llm_used, candidates) = discover_candidates(&cfg.sources_path, &llm, &sink)
        .await
        .map_err(|e| e.to_string())?;

    if !llm_used {
        return Err("LLM_API_KEY не задан — укажите ключ на вкладке «Настройки».".to_string());
    }

    if let Ok(mut st) = load_state(&cfg.state_path) {
        st.last_discovery = Some(Utc::now());
        let _ = save_state(&cfg.state_path, &st);
    }
    let _ = app.emit("state-updated", ());
    Ok(candidates)
}

#[tauri::command]
async fn approve_discovered_source(
    app: AppHandle,
    state: State<'_, AppState>,
    url: String,
) -> Result<Vec<String>, String> {
    let cfg = state.settings.read().await.to_run_config();
    let mut current = read_lines_clean(&cfg.sources_path).unwrap_or_default();
    let trimmed = url.trim().to_string();
    if !trimmed.is_empty() && !current.contains(&trimmed) {
        current.push(trimmed.clone());
        write_sources(&cfg.sources_path, &current).map_err(|e| e.to_string())?;
        let sink = make_sink(&app, &state.logs);
        sink.log(
            LogLevel::Success,
            "discover",
            format!("Одобрен и добавлен источник: {}", trimmed),
        );
        let _ = app.emit("state-updated", ());
    }
    Ok(current)
}

#[tauri::command]
async fn get_whitelist(state: State<'_, AppState>) -> Result<Vec<String>, String> {
    let cfg = state.settings.read().await.to_run_config();
    read_whitelist(&cfg.whitelist_path).map_err(|e| e.to_string())
}

#[tauri::command]
async fn save_whitelist(
    app: AppHandle,
    state: State<'_, AppState>,
    domains: Vec<String>,
) -> Result<Vec<String>, String> {
    let cfg = state.settings.read().await.to_run_config();
    write_whitelist(&cfg.whitelist_path, &domains).map_err(|e| e.to_string())?;
    let clean = read_whitelist(&cfg.whitelist_path).map_err(|e| e.to_string())?;
    let sink = make_sink(&app, &state.logs);
    sink.log(
        LogLevel::Success,
        "whitelist",
        format!("Сохранено {} доменов в sni_whitelist.txt", clean.len()),
    );
    let _ = app.emit("state-updated", ());
    Ok(clean)
}

#[tauri::command]
async fn get_settings(state: State<'_, AppState>) -> Result<AppSettings, String> {
    Ok(state.settings.read().await.clone())
}

#[tauri::command]
async fn save_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    new_settings: AppSettings,
) -> Result<AppSettings, String> {
    persist_settings(&new_settings).map_err(|e| e.to_string())?;
    {
        let mut guard = state.settings.write().await;
        *guard = new_settings.clone();
    }
    let sink = make_sink(&app, &state.logs);
    sink.log(LogLevel::Success, "settings", "Настройки сохранены");
    let _ = app.emit("state-updated", ());
    Ok(new_settings)
}

#[tauri::command]
async fn fetch_available_models(base_url: String, api_key: String) -> Result<Vec<String>, String> {
    fetch_llm_models(&base_url, &api_key)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn test_telegram(bot_token: String, chat_id: String) -> Result<(), String> {
    let cfg = inxy_sub_core::models::TelegramConfig {
        bot_token,
        chat_id,
        alert_threshold: 5,
    };
    send_test_alert(&cfg).await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn get_recent_logs(state: State<'_, AppState>) -> Result<Vec<LogEvent>, String> {
    let guard = state.logs.read().map_err(|e| e.to_string())?;
    Ok(guard.clone())
}

#[tauri::command]
async fn clear_logs(state: State<'_, AppState>) -> Result<(), String> {
    if let Ok(mut guard) = state.logs.write() {
        guard.clear();
    }
    Ok(())
}

#[tauri::command]
async fn get_subscription_content(
    state: State<'_, AppState>,
    kind: String,
) -> Result<String, String> {
    let cfg = state.settings.read().await.to_run_config();
    let filename = match kind.as_str() {
        "sub" => "sub.txt",
        "sub_b64" => "sub_b64.txt",
        "sub_reality" => "sub_reality.txt",
        "sub_all" => "sub_all.txt",
        _ => return Err("Неизвестный тип подписки".to_string()),
    };
    let path = cfg.output_dir.join(filename);
    fs::read_to_string(&path).map_err(|_| {
        format!(
            "Файл {} ещё не создан. Запустите «Обновить и проверить сейчас».",
            filename
        )
    })
}

fn setup_tray(app: &AppHandle) -> tauri::Result<()> {
    let show_item = MenuItemBuilder::new("Открыть INXY Sub Manager")
        .id("show")
        .build(app)?;
    let run_item = MenuItemBuilder::new("Обновить и проверить сейчас")
        .id("run_now")
        .build(app)?;
    let quit_item = MenuItemBuilder::new("Выход").id("quit").build(app)?;

    let menu = MenuBuilder::new(app)
        .items(&[&show_item, &run_item, &quit_item])
        .build()?;

    let mut builder = TrayIconBuilder::with_id("main-tray")
        .menu(&menu)
        .tooltip("INXY Sub Manager")
        .show_menu_on_left_click(false)
        .on_menu_event(|app_handle, event| match event.id().as_ref() {
            "show" => {
                if let Some(window) = app_handle.get_webview_window("main") {
                    let _ = window.show();
                    let _ = window.unminimize();
                    let _ = window.set_focus();
                }
            }
            "run_now" => {
                let handle = app_handle.clone();
                tauri::async_runtime::spawn(async move {
                    let st = handle.state::<AppState>();
                    let _ = execute_pipeline_internal(
                        handle.clone(),
                        st.settings.clone(),
                        st.is_running.clone(),
                        st.cancel_flag.clone(),
                        st.logs.clone(),
                    )
                    .await;
                });
            }
            "quit" => {
                app_handle.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                let app = tray.app_handle();
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.show();
                    let _ = window.unminimize();
                    let _ = window.set_focus();
                }
            }
        });

    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.to_owned());
    }

    let _tray = builder.build(app)?;
    Ok(())
}

fn spawn_background_scheduler(
    app: AppHandle,
    settings: Arc<RwLock<AppSettings>>,
    is_running: Arc<AtomicBool>,
    cancel_flag: Arc<AtomicBool>,
    logs: Arc<StdRwLock<Vec<LogEvent>>>,
) {
    tauri::async_runtime::spawn(async move {
        let mut last_auto_run = Instant::now();
        loop {
            tokio::time::sleep(Duration::from_secs(30)).await;
            let (enabled, interval_mins) = {
                let s = settings.read().await;
                (s.auto_check_enabled, s.auto_check_interval_mins.max(5))
            };
            if !enabled {
                last_auto_run = Instant::now();
                continue;
            }
            if last_auto_run.elapsed() >= Duration::from_secs(interval_mins * 60)
                && !is_running.load(Ordering::SeqCst)
            {
                last_auto_run = Instant::now();
                let sink = make_sink(&app, &logs);
                sink.log(
                    LogLevel::Info,
                    "scheduler",
                    format!(
                        "Запуск фоновой автопроверки (интервал {} мин)...",
                        interval_mins
                    ),
                );
                let _ = execute_pipeline_internal(
                    app.clone(),
                    settings.clone(),
                    is_running.clone(),
                    cancel_flag.clone(),
                    logs.clone(),
                )
                .await;
            }
        }
    });
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .try_init();

    let initial_settings = load_or_default_settings();
    let app_state = AppState {
        settings: Arc::new(RwLock::new(initial_settings)),
        is_running: Arc::new(AtomicBool::new(false)),
        cancel_flag: Arc::new(AtomicBool::new(false)),
        logs: Arc::new(StdRwLock::new(Vec::new())),
    };

    let settings_for_close = app_state.settings.clone();
    let settings_for_sched = app_state.settings.clone();
    let running_for_sched = app_state.is_running.clone();
    let cancel_for_sched = app_state.cancel_flag.clone();
    let logs_for_sched = app_state.logs.clone();

    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .manage(app_state)
        .setup(move |app| {
            let handle = app.handle().clone();
            let _ = setup_tray(&handle);
            spawn_background_scheduler(
                handle,
                settings_for_sched,
                running_for_sched,
                cancel_for_sched,
                logs_for_sched,
            );
            Ok(())
        })
        .on_window_event(move |window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let minimize_to_tray = settings_for_close
                    .try_read()
                    .map(|s| s.minimize_to_tray)
                    .unwrap_or(false);
                if minimize_to_tray {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_dashboard_state,
            run_full_pipeline,
            cancel_pipeline,
            check_single_node,
            toggle_node_quarantine,
            delete_node,
            get_sources,
            save_sources,
            check_single_source,
            check_all_sources,
            discover_sources_ai,
            approve_discovered_source,
            get_whitelist,
            save_whitelist,
            get_settings,
            save_settings,
            fetch_available_models,
            test_telegram,
            get_recent_logs,
            clear_logs,
            get_subscription_content,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
