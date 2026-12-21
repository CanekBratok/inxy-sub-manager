use crate::io_files::write_atomic;
use crate::models::{NodeRecord, ProxyNode, StateFile};
use anyhow::{Context, Result};
use chrono::Utc;
use std::cmp::Ordering;
use std::fs;
use std::path::Path;

pub fn load_state(path: &Path) -> Result<StateFile> {
    if !path.exists() {
        return Ok(StateFile::default());
    }
    let content = fs::read_to_string(path)
        .with_context(|| format!("Failed to read state file {}", path.display()))?;
    if content.trim().is_empty() {
        return Ok(StateFile::default());
    }
    let state: StateFile = serde_json::from_str(&content)
        .with_context(|| format!("Failed to parse state file {}", path.display()))?;
    Ok(state)
}

pub fn save_state(path: &Path, state: &StateFile) -> Result<()> {
    let serialized = serde_json::to_string_pretty(state)?;
    write_atomic(path, &serialized)
}

pub fn record_check_outcome(
    state: &mut StateFile,
    node: &ProxyNode,
    success: bool,
    latency_ms: Option<u64>,
    country: Option<String>,
    is_real_check: bool,
    max_fails: u32,
) {
    let now = Utc::now();
    let max_fails = max_fails.max(1);

    if let Some(existing) = state.nodes.get_mut(&node.id) {
        existing.raw_uri = node.raw_uri.clone();
        existing.sni = node.sni.clone();
        existing.ws_host = node.ws_host.clone();
        existing.security = node.security.clone();
        existing.transport = node.transport.clone();
        existing.last_seen = now;
        existing.last_checked = now;
        existing.total_checks = existing.total_checks.saturating_add(1);
        existing.last_check_real = is_real_check;

        if let Some(c) = country.filter(|s| !s.is_empty() && s != "XX") {
            existing.country = c;
        }

        if success {
            existing.success_count = existing.success_count.saturating_add(1);
            existing.consecutive_failures = 0;
            existing.quarantined = existing.manual_quarantine;
            if let Some(ms) = latency_ms {
                existing.last_latency_ms = Some(ms);
                existing.avg_latency_ms = Some(match existing.avg_latency_ms {
                    Some(prev) => ((prev as f64 * 0.7) + (ms as f64 * 0.3)).round() as u64,
                    None => ms,
                });
            }
        } else {
            existing.consecutive_failures = existing.consecutive_failures.saturating_add(1);
            existing.quarantined = true;
            if existing.consecutive_failures >= max_fails && !existing.manual_quarantine {
                state.nodes.remove(&node.id);
            }
        }
    } else if success {
        // Only insert newly discovered nodes if they pass verification
        state.nodes.insert(
            node.id.clone(),
            NodeRecord {
                id: node.id.clone(),
                raw_uri: node.raw_uri.clone(),
                protocol: node.protocol,
                host: node.host.clone(),
                port: node.port,
                sni: node.sni.clone(),
                ws_host: node.ws_host.clone(),
                security: node.security.clone(),
                transport: node.transport.clone(),
                success_count: 1,
                total_checks: 1,
                consecutive_failures: 0,
                last_latency_ms: latency_ms,
                avg_latency_ms: latency_ms,
                country: country.unwrap_or_else(|| "XX".to_string()),
                quarantined: false,
                manual_quarantine: false,
                first_seen: now,
                last_seen: now,
                last_checked: now,
                last_check_real: is_real_check,
            },
        );
    }
}

pub fn sort_records_by_rank(records: &mut [NodeRecord]) {
    records.sort_by(|a, b| {
        // 1. Healthy (non-quarantined) first, quarantined lowered in priority
        let qa = a.quarantined || a.manual_quarantine;
        let qb = b.quarantined || b.manual_quarantine;
        qa.cmp(&qb)
            // 2. Higher uptime first
            .then_with(|| {
                b.uptime_percent()
                    .partial_cmp(&a.uptime_percent())
                    .unwrap_or(Ordering::Equal)
            })
            // 3. Lower latency first
            .then_with(|| {
                let la = a.last_latency_ms.or(a.avg_latency_ms).unwrap_or(u64::MAX);
                let lb = b.last_latency_ms.or(b.avg_latency_ms).unwrap_or(u64::MAX);
                la.cmp(&lb)
            })
            // 4. More successful checks first as deterministic tie-breaker
            .then_with(|| b.success_count.cmp(&a.success_count))
            .then_with(|| a.id.cmp(&b.id))
    });
}

pub fn ranked_records(state: &StateFile) -> Vec<NodeRecord> {
    let mut list: Vec<NodeRecord> = state.nodes.values().cloned().collect();
    sort_records_by_rank(&mut list);
    list
}
