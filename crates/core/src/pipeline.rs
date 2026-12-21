use crate::checker::{build_tls_connector, check_node_stage1, run_stage1_checks};
use crate::events::{LogLevel, SharedSink};
use crate::fetcher::fetch_all_sources;
use crate::filter::matches_whitelist_policy;
use crate::geoip::GeoIpResolver;
use crate::io_files::{read_lines_clean, read_whitelist};
use crate::models::{
    PipelineReport, Protocol, ProxyNode, RunConfig, RunStats, SingleCheckResult, StateFile,
};
use crate::parser::{deduplicate_nodes, parse_uri};
use crate::real_check::{check_node_real, run_stage2_real_checks, DetectedEngines};
use crate::state::{load_state, record_check_outcome, save_state};
use crate::subscription::export_subscriptions;
use crate::telegram::maybe_send_low_nodes_alert;
use anyhow::Result;
use chrono::Utc;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

pub async fn run_pipeline(
    cfg: &RunConfig,
    sink: SharedSink,
    cancel: Arc<AtomicBool>,
) -> Result<PipelineReport> {
    let started = Instant::now();
    sink.log(
        LogLevel::Info,
        "pipeline",
        format!(
            "Запуск проверки: whitelist={}, vless_only={}, real_check={}, top={}, max_fails={}",
            cfg.whitelist_enabled, cfg.vless_only, cfg.real_check_enabled, cfg.top_limit, cfg.max_fails
        ),
    );

    let mut state = load_state(&cfg.state_path).unwrap_or_else(|e| {
        sink.log(
            LogLevel::Warn,
            "state",
            format!("Не удалось загрузить state.json ({}), создан новый", e),
        );
        StateFile::default()
    });

    let sources = read_lines_clean(&cfg.sources_path)?;
    let sni_whitelist = read_whitelist(&cfg.whitelist_path)?;
    sink.log(
        LogLevel::Info,
        "pipeline",
        format!(
            "Источников: {}, доменов в sni_whitelist.txt: {}",
            sources.len(),
            sni_whitelist.len()
        ),
    );

    // 1. Fetch all sources in parallel
    let fetch_res = fetch_all_sources(&sources, cfg.fetch_timeout_secs, &sink, &cancel).await;
    if cancel.load(Ordering::Relaxed) {
        return finish_cancelled(cfg, &state, &sink, started);
    }

    let raw_extracted = fetch_res.nodes.len();

    // 2. Merge previously tracked nodes from state.json so working nodes get re-checked
    let mut combined: Vec<ProxyNode> = fetch_res.nodes;
    let mut restored_from_state = 0usize;
    for rec in state.nodes.values() {
        if rec.manual_quarantine {
            continue;
        }
        if let Some(parsed) = parse_uri(&rec.raw_uri) {
            combined.push(parsed);
            restored_from_state += 1;
        }
    }

    let unique_nodes = deduplicate_nodes(combined);
    let unique_count = unique_nodes.len();
    sink.log(
        LogLevel::Info,
        "parser",
        format!(
            "Извлечено {} записей (+{} из state.json) -> {} уникальных узлов",
            raw_extracted, restored_from_state, unique_count
        ),
    );

    // 3. Protocol & Whitelist filtering
    let protocol_nodes: Vec<ProxyNode> = if cfg.vless_only {
        let kept: Vec<ProxyNode> = unique_nodes
            .into_iter()
            .filter(|n| n.protocol == Protocol::Vless)
            .collect();
        sink.log(
            LogLevel::Info,
            "filter",
            format!(
                "Фильтр --vless-only: осталось {} VLESS узлов из {}",
                kept.len(),
                unique_count
            ),
        );
        kept
    } else {
        unique_nodes
    };

    let pre_whitelist_count = protocol_nodes.len();
    let filtered_nodes: Vec<ProxyNode> = if cfg.whitelist_enabled {
        let kept: Vec<ProxyNode> = protocol_nodes
            .into_iter()
            .filter(|node| matches_whitelist_policy(node, &sni_whitelist))
            .collect();
        sink.log(
            LogLevel::Info,
            "filter",
            format!(
                "Фильтр --whitelist: осталось {} из {} узлов (отсеяно {})",
                kept.len(),
                pre_whitelist_count,
                pre_whitelist_count.saturating_sub(kept.len())
            ),
        );
        kept
    } else {
        protocol_nodes
    };
    let after_whitelist = filtered_nodes.len();

    if cancel.load(Ordering::Relaxed) {
        return finish_cancelled(cfg, &state, &sink, started);
    }

    // 4. Stage 1: TCP + TLS handshake check
    let stage1_results = run_stage1_checks(
        filtered_nodes,
        cfg.stage1_concurrency,
        cfg.stage1_timeout_ms,
        &sink,
        &cancel,
    )
    .await;

    if cancel.load(Ordering::Relaxed) {
        return finish_cancelled(cfg, &state, &sink, started);
    }

    let mut stage1_passed_nodes = Vec::new();
    let mut stage1_latencies: HashMap<String, Option<u64>> = HashMap::new();
    let mut failed_nodes: Vec<ProxyNode> = Vec::new();

    for res in stage1_results {
        if res.ok {
            stage1_latencies.insert(res.node.id.clone(), res.latency_ms);
            stage1_passed_nodes.push(res.node);
        } else {
            failed_nodes.push(res.node);
        }
    }
    let stage1_passed = stage1_passed_nodes.len();

    // 5. Stage 2: Optional real traffic verification via xray / sing-box
    let engines = DetectedEngines::detect(
        &cfg.work_dir,
        cfg.xray_bin.as_deref(),
        cfg.singbox_bin.as_deref(),
    );

    let mut real_check_used = false;
    let real_check_engine = engines.summary();
    let mut final_alive: Vec<(ProxyNode, Option<u64>, bool)> = Vec::new();

    if cfg.real_check_enabled {
        if engines.any_available() {
            real_check_used = true;
            let stage2_results = run_stage2_real_checks(
                stage1_passed_nodes,
                &engines,
                cfg.stage2_concurrency,
                cfg.stage2_timeout_ms,
                &sink,
                &cancel,
            )
            .await;

            if cancel.load(Ordering::Relaxed) {
                return finish_cancelled(cfg, &state, &sink, started);
            }

            for res in stage2_results {
                if res.ok {
                    final_alive.push((res.node, res.latency_ms, true));
                } else {
                    failed_nodes.push(res.node);
                }
            }
        } else {
            sink.log(
                LogLevel::Warn,
                "stage2",
                "Флаг --real-check активен, но бинарники xray / sing-box не найдены в PATH — используются результаты TCP/TLS",
            );
            for node in stage1_passed_nodes {
                let lat = stage1_latencies.get(&node.id).copied().flatten();
                final_alive.push((node, lat, false));
            }
        }
    } else {
        for node in stage1_passed_nodes {
            let lat = stage1_latencies.get(&node.id).copied().flatten();
            final_alive.push((node, lat, false));
        }
    }

    let stage2_passed = if real_check_used {
        final_alive.len()
    } else {
        0
    };

    // 6. GeoIP lookup for alive nodes
    let alive_total = final_alive.len();
    sink.progress(
        "geoip",
        0,
        alive_total,
        "Определение стран (GeoIP) и обновление state.json...",
        false,
    );
    let geoip = GeoIpResolver::load(&cfg.geoip_path, &sink);
    let mut checked_ids = HashSet::new();

    for (idx, (node, latency_ms, is_real)) in final_alive.into_iter().enumerate() {
        let country = if geoip.is_loaded() {
            Some(geoip.resolve_country(&node.host).await)
        } else {
            None
        };
        checked_ids.insert(node.id.clone());
        record_check_outcome(
            &mut state,
            &node,
            true,
            latency_ms,
            country,
            is_real,
            cfg.max_fails,
        );
        if (idx + 1) % 25 == 0 {
            sink.progress("geoip", idx + 1, alive_total, "Обновление GeoIP...", false);
        }
    }

    for node in failed_nodes {
        checked_ids.insert(node.id.clone());
        record_check_outcome(
            &mut state,
            &node,
            false,
            None,
            None,
            real_check_used,
            cfg.max_fails,
        );
    }

    // If whitelist is active, also prune stale previously-saved nodes that were filtered out and not re-checked
    if cfg.whitelist_enabled && !sni_whitelist.is_empty() {
        let stale_ids: Vec<String> = state
            .nodes
            .iter()
            .filter(|(id, rec)| !checked_ids.contains(*id) && !rec.manual_quarantine)
            .map(|(id, _)| id.clone())
            .collect();
        for id in stale_ids {
            let should_remove = state
                .nodes
                .get(&id)
                .and_then(|rec| parse_uri(&rec.raw_uri))
                .map(|parsed| !matches_whitelist_policy(&parsed, &sni_whitelist))
                .unwrap_or(false);
            if should_remove {
                state.nodes.remove(&id);
            }
        }
    }

    // 7. Compute stats & export subscriptions
    let active_records: Vec<_> = state
        .nodes
        .values()
        .filter(|r| !r.quarantined && !r.manual_quarantine)
        .collect();
    let active_alive = active_records.len();
    let quarantined_count = state.nodes.len().saturating_sub(active_alive);

    let latencies: Vec<u64> = active_records
        .iter()
        .filter_map(|r| r.last_latency_ms.or(r.avg_latency_ms))
        .collect();
    let avg_latency_ms = if latencies.is_empty() {
        None
    } else {
        Some(latencies.iter().sum::<u64>() / latencies.len() as u64)
    };
    let avg_uptime_pct = if active_records.is_empty() {
        0.0
    } else {
        active_records.iter().map(|r| r.uptime_percent()).sum::<f64>()
            / active_records.len() as f64
    };

    let exported = export_subscriptions(&state, &cfg.output_dir, cfg.top_limit)?;

    let stats = RunStats {
        sources_total: fetch_res.sources_total,
        sources_ok: fetch_res.sources_ok,
        raw_extracted,
        unique_candidates: unique_count,
        after_whitelist,
        stage1_passed,
        stage2_passed,
        active_alive,
        quarantined_count,
        exported_top: exported.exported_top,
        exported_reality: exported.exported_reality,
        exported_all: exported.exported_all,
        avg_latency_ms,
        avg_uptime_pct: (avg_uptime_pct * 10.0).round() / 10.0,
        duration_secs: (started.elapsed().as_secs_f64() * 10.0).round() / 10.0,
        real_check_used,
        real_check_engine,
    };

    state.last_updated = Some(Utc::now());
    state.total_sources = sources.len();
    state.last_run_stats = stats.clone();
    save_state(&cfg.state_path, &state)?;

    sink.log(
        LogLevel::Success,
        "export",
        format!(
            "Подписки сохранены: sub.txt ({}), sub_reality.txt ({}), sub_all.txt ({}) за {:.1}с",
            exported.exported_top,
            exported.exported_reality,
            exported.exported_all,
            stats.duration_secs
        ),
    );

    // 8. Telegram alert if alive nodes < threshold
    let telegram_alert_sent = maybe_send_low_nodes_alert(&cfg.telegram, &stats, &sink).await;

    sink.progress(
        "done",
        1,
        1,
        format!(
            "Готово! Живых узлов: {}, средний пинг: {}мс",
            stats.active_alive,
            stats
                .avg_latency_ms
                .map(|m| m.to_string())
                .unwrap_or_else(|| "-".to_string())
        ),
        true,
    );

    Ok(PipelineReport {
        stats,
        cancelled: false,
        telegram_alert_sent,
        sub_path: exported.sub_path,
        sub_b64_path: exported.sub_b64_path,
        sub_reality_path: exported.sub_reality_path,
        sub_all_path: exported.sub_all_path,
    })
}

fn finish_cancelled(
    cfg: &RunConfig,
    state: &StateFile,
    sink: &SharedSink,
    started: Instant,
) -> Result<PipelineReport> {
    sink.log(LogLevel::Warn, "pipeline", "Проверка остановлена пользователем");
    sink.progress("cancelled", 0, 1, "Проверка отменена", true);
    let mut stats = state.last_run_stats.clone();
    stats.duration_secs = (started.elapsed().as_secs_f64() * 10.0).round() / 10.0;
    Ok(PipelineReport {
        stats,
        cancelled: true,
        telegram_alert_sent: false,
        sub_path: cfg.output_dir.join("sub.txt"),
        sub_b64_path: cfg.output_dir.join("sub_b64.txt"),
        sub_reality_path: cfg.output_dir.join("sub_reality.txt"),
        sub_all_path: cfg.output_dir.join("sub_all.txt"),
    })
}

pub async fn check_single_node_by_id(
    cfg: &RunConfig,
    node_id: &str,
    sink: SharedSink,
) -> Result<SingleCheckResult> {
    let mut state = load_state(&cfg.state_path)?;
    let rec = state
        .nodes
        .get(node_id)
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("Узел не найден в state.json"))?;

    let node = parse_uri(&rec.raw_uri)
        .ok_or_else(|| anyhow::anyhow!("Не удалось распарсить URI узла"))?;

    let connector = build_tls_connector();
    let s1 = check_node_stage1(&node, &connector, cfg.stage1_timeout_ms).await;

    if !s1.ok {
        record_check_outcome(
            &mut state,
            &node,
            false,
            None,
            None,
            false,
            cfg.max_fails.max(3),
        );
        save_state(&cfg.state_path, &state)?;
        let _ = export_subscriptions(&state, &cfg.output_dir, cfg.top_limit);
        sink.log(
            LogLevel::Warn,
            "node-check",
            format!(
                "Узел {}:{} не прошёл TCP/TLS: {}",
                node.host,
                node.port,
                s1.error.as_deref().unwrap_or("failed")
            ),
        );
        return Ok(SingleCheckResult {
            node_id: node_id.to_string(),
            stage1_ok: false,
            stage2_ok: None,
            latency_ms: None,
            engine: None,
            error: s1.error,
            updated_record: state.nodes.get(node_id).cloned(),
        });
    }

    let engines = DetectedEngines::detect(
        &cfg.work_dir,
        cfg.xray_bin.as_deref(),
        cfg.singbox_bin.as_deref(),
    );

    let (final_ok, final_lat, stage2_ok, engine, error, is_real) =
        if cfg.real_check_enabled && engines.any_available() {
            let s2 = check_node_real(&node, &engines, cfg.stage2_timeout_ms).await;
            (s2.ok, s2.latency_ms, Some(s2.ok), s2.engine, s2.error, true)
        } else {
            (true, s1.latency_ms, None, None, None, false)
        };

    let geoip = GeoIpResolver::load(&cfg.geoip_path, &sink);
    let country = if final_ok && geoip.is_loaded() {
        Some(geoip.resolve_country(&node.host).await)
    } else {
        None
    };

    record_check_outcome(
        &mut state,
        &node,
        final_ok,
        final_lat,
        country,
        is_real,
        cfg.max_fails.max(3),
    );
    save_state(&cfg.state_path, &state)?;
    let _ = export_subscriptions(&state, &cfg.output_dir, cfg.top_limit);

    if final_ok {
        sink.log(
            LogLevel::Success,
            "node-check",
            format!(
                "Узел {}:{} работает ({}мс)",
                node.host,
                node.port,
                final_lat.unwrap_or(0)
            ),
        );
    } else {
        sink.log(
            LogLevel::Warn,
            "node-check",
            format!(
                "Узел {}:{} провалил real-check: {}",
                node.host,
                node.port,
                error.as_deref().unwrap_or("failed")
            ),
        );
    }

    Ok(SingleCheckResult {
        node_id: node_id.to_string(),
        stage1_ok: true,
        stage2_ok,
        latency_ms: final_lat,
        engine,
        error,
        updated_record: state.nodes.get(node_id).cloned(),
    })
}
