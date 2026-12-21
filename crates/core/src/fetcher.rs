use crate::events::{LogLevel, SharedSink};
use crate::models::{Protocol, ProxyNode, SourceCheckResult};
use crate::parser::extract_unique_nodes;
use futures::stream::{self, StreamExt};
use reqwest::Client;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub fn build_http_client(timeout_secs: u64) -> anyhow::Result<Client> {
    let client = Client::builder()
        .timeout(Duration::from_secs(timeout_secs))
        .connect_timeout(Duration::from_secs(timeout_secs.min(8)))
        .user_agent("inxy-sub-manager/0.1 (+https://github.com)")
        .redirect(reqwest::redirect::Policy::limited(5))
        .build()?;
    Ok(client)
}

pub async fn check_source_url(client: &Client, url: &str) -> SourceCheckResult {
    let started = Instant::now();
    match client.get(url).send().await {
        Ok(resp) => {
            let status = resp.status();
            let status_code = Some(status.as_u16());
            if !status.is_success() {
                return SourceCheckResult {
                    url: url.to_string(),
                    ok: false,
                    status_code,
                    latency_ms: started.elapsed().as_millis() as u64,
                    valid_nodes: 0,
                    vless_nodes: 0,
                    error: Some(format!("HTTP {}", status.as_u16())),
                };
            }
            match resp.text().await {
                Ok(body) => {
                    let nodes = extract_unique_nodes(&body);
                    let valid_nodes = nodes.len();
                    let vless_nodes = nodes
                        .iter()
                        .filter(|n| n.protocol == Protocol::Vless)
                        .count();
                    SourceCheckResult {
                        url: url.to_string(),
                        ok: valid_nodes > 0,
                        status_code,
                        latency_ms: started.elapsed().as_millis() as u64,
                        valid_nodes,
                        vless_nodes,
                        error: if valid_nodes == 0 {
                            Some("No valid proxy configs found".to_string())
                        } else {
                            None
                        },
                    }
                }
                Err(e) => SourceCheckResult {
                    url: url.to_string(),
                    ok: false,
                    status_code,
                    latency_ms: started.elapsed().as_millis() as u64,
                    valid_nodes: 0,
                    vless_nodes: 0,
                    error: Some(format!("Body read error: {}", e)),
                },
            }
        }
        Err(e) => SourceCheckResult {
            url: url.to_string(),
            ok: false,
            status_code: None,
            latency_ms: started.elapsed().as_millis() as u64,
            valid_nodes: 0,
            vless_nodes: 0,
            error: Some(e.to_string()),
        },
    }
}

pub struct FetchBatchResult {
    pub sources_total: usize,
    pub sources_ok: usize,
    pub nodes: Vec<ProxyNode>,
}

pub async fn fetch_all_sources(
    urls: &[String],
    timeout_secs: u64,
    sink: &SharedSink,
    cancel: &Arc<AtomicBool>,
) -> FetchBatchResult {
    let total = urls.len();
    if total == 0 {
        sink.log(LogLevel::Warn, "fetch", "sources.txt пуст — загрузка пропущена");
        return FetchBatchResult {
            sources_total: 0,
            sources_ok: 0,
            nodes: Vec::new(),
        };
    }

    let client = match build_http_client(timeout_secs) {
        Ok(c) => c,
        Err(e) => {
            sink.log(LogLevel::Error, "fetch", format!("Не удалось создать HTTP-клиент: {}", e));
            return FetchBatchResult {
                sources_total: total,
                sources_ok: 0,
                nodes: Vec::new(),
            };
        }
    };

    sink.progress("fetch", 0, total, "Загрузка источников...", false);
    let completed = Arc::new(AtomicUsize::new(0));
    let ok_count = Arc::new(AtomicUsize::new(0));

    let results: Vec<Vec<ProxyNode>> = stream::iter(urls.iter().cloned())
        .map(|url| {
            let client = client.clone();
            let sink = sink.clone();
            let completed = completed.clone();
            let ok_count = ok_count.clone();
            let cancel = cancel.clone();
            async move {
                if cancel.load(Ordering::Relaxed) {
                    return Vec::new();
                }
                let started = Instant::now();
                let nodes = match client.get(&url).send().await {
                    Ok(resp) => {
                        let status = resp.status();
                        if !status.is_success() {
                            sink.log(
                                LogLevel::Warn,
                                "fetch",
                                format!("Источник вернул HTTP {}: {}", status.as_u16(), url),
                            );
                            Vec::new()
                        } else {
                            match resp.text().await {
                                Ok(body) => {
                                    let parsed = extract_unique_nodes(&body);
                                    if parsed.is_empty() {
                                        sink.log(
                                            LogLevel::Warn,
                                            "fetch",
                                            format!("0 валидных ключей в источнике: {}", url),
                                        );
                                    } else {
                                        ok_count.fetch_add(1, Ordering::Relaxed);
                                        sink.log(
                                            LogLevel::Success,
                                            "fetch",
                                            format!(
                                                "{} ключей за {}мс — {}",
                                                parsed.len(),
                                                started.elapsed().as_millis(),
                                                url
                                            ),
                                        );
                                    }
                                    parsed
                                }
                                Err(e) => {
                                    sink.log(
                                        LogLevel::Warn,
                                        "fetch",
                                        format!("Ошибка чтения тела {}: {}", url, e),
                                    );
                                    Vec::new()
                                }
                            }
                        }
                    }
                    Err(e) => {
                        sink.log(
                            LogLevel::Warn,
                            "fetch",
                            format!("Таймаут/ошибка источника {}: {}", url, e),
                        );
                        Vec::new()
                    }
                };

                let done_now = completed.fetch_add(1, Ordering::Relaxed) + 1;
                sink.progress(
                    "fetch",
                    done_now,
                    total,
                    format!("Загружено источников: {}/{}", done_now, total),
                    false,
                );
                nodes
            }
        })
        .buffer_unordered(16)
        .collect()
        .await;

    let mut all_nodes = Vec::new();
    for batch in results {
        all_nodes.extend(batch);
    }

    FetchBatchResult {
        sources_total: total,
        sources_ok: ok_count.load(Ordering::Relaxed),
        nodes: all_nodes,
    }
}
