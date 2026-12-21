use crate::events::{LogLevel, SharedSink};
use crate::fetcher::{build_http_client, check_source_url};
use crate::io_files::{read_lines_clean, write_sources};
use crate::models::{DiscoveredSource, DiscoveryReport, LlmConfig};
use anyhow::{anyhow, Context, Result};
use futures::stream::{self, StreamExt};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::Duration;

const GITHUB_SEARCH_QUERIES: &[&str] = &[
    "vless reality",
    "free vpn russia",
    "xray whitelist",
    "vless whitelist russia",
];

#[derive(Debug, Deserialize)]
struct GitHubSearchResponse {
    items: Vec<GitHubRepoItem>,
}

#[derive(Debug, Deserialize, Clone)]
struct GitHubRepoItem {
    full_name: String,
    description: Option<String>,
    default_branch: Option<String>,
    updated_at: Option<String>,
    stargazers_count: Option<u64>,
    archived: Option<bool>,
}

#[derive(Debug, Deserialize)]
struct GitHubContentEntry {
    name: String,
    path: String,
    #[serde(rename = "type")]
    entry_type: String,
}

#[derive(Debug, Serialize)]
struct RepoSummaryForLlm {
    repo: String,
    default_branch: String,
    updated_at: String,
    stars: u64,
    description: String,
    candidate_files: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct LlmChatResponse {
    choices: Vec<LlmChoice>,
}

#[derive(Debug, Deserialize)]
struct LlmChoice {
    message: LlmMessage,
}

#[derive(Debug, Deserialize)]
struct LlmMessage {
    content: Option<String>,
}

#[derive(Debug, Deserialize)]
struct LlmDiscoveryPayload {
    #[serde(default)]
    sources: Vec<LlmCandidateItem>,
}

#[derive(Debug, Deserialize)]
struct LlmCandidateItem {
    repo: String,
    raw_url: String,
    #[serde(default)]
    reason: String,
    #[serde(default = "default_confidence")]
    confidence: f32,
}

fn default_confidence() -> f32 {
    0.7
}

#[derive(Debug, Deserialize)]
struct ModelsListResponse {
    data: Vec<ModelEntry>,
}

#[derive(Debug, Deserialize)]
struct ModelEntry {
    id: String,
}

pub async fn fetch_llm_models(base_url: &str, api_key: &str) -> Result<Vec<String>> {
    if api_key.trim().is_empty() {
        return Err(anyhow!("Укажите LLM_API_KEY для получения списка моделей"));
    }
    let client = Client::builder()
        .timeout(Duration::from_secs(15))
        .user_agent("inxy-sub-manager/0.1")
        .build()?;

    let base = base_url.trim().trim_end_matches('/');
    let url = if base.ends_with("/models") {
        base.to_string()
    } else if let Some(prefix) = base.strip_suffix("/chat/completions") {
        format!("{}/models", prefix)
    } else {
        format!("{}/models", base)
    };

    let resp = client
        .get(&url)
        .bearer_auth(api_key.trim())
        .send()
        .await
        .with_context(|| format!("Ошибка запроса к {}", url))?;

    if !resp.status().is_success() {
        let code = resp.status();
        let text = resp.text().await.unwrap_or_default();
        return Err(anyhow!("Провайдер вернул HTTP {}: {}", code, text));
    }

    let parsed: ModelsListResponse = resp.json().await?;
    let mut ids: Vec<String> = parsed.data.into_iter().map(|m| m.id).collect();
    ids.sort();
    ids.dedup();
    Ok(ids)
}

fn build_github_client(github_token: Option<&str>) -> Result<Client> {
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert(
        reqwest::header::ACCEPT,
        reqwest::header::HeaderValue::from_static("application/vnd.github+json"),
    );
    if let Some(tok) = github_token.filter(|s| !s.trim().is_empty()) {
        let val = reqwest::header::HeaderValue::from_str(&format!("Bearer {}", tok.trim()))?;
        headers.insert(reqwest::header::AUTHORIZATION, val);
    }
    let client = Client::builder()
        .timeout(Duration::from_secs(15))
        .user_agent("inxy-sub-manager/0.1")
        .default_headers(headers)
        .build()?;
    Ok(client)
}

async fn search_github_repositories(
    gh: &Client,
    sink: &SharedSink,
) -> Vec<GitHubRepoItem> {
    let mut by_name: HashMap<String, GitHubRepoItem> = HashMap::new();

    for (idx, query) in GITHUB_SEARCH_QUERIES.iter().enumerate() {
        sink.progress(
            "discover",
            idx,
            GITHUB_SEARCH_QUERIES.len(),
            format!("GitHub Search API: запрос «{}»...", query),
            false,
        );

        let url = format!(
            "https://api.github.com/search/repositories?q={}&sort=updated&order=desc&per_page=10",
            url::form_urlencoded::byte_serialize(query.as_bytes()).collect::<String>()
        );

        match gh.get(&url).send().await {
            Ok(resp) => {
                if !resp.status().is_success() {
                    let status = resp.status();
                    sink.log(
                        LogLevel::Warn,
                        "discover",
                        format!("GitHub Search вернул HTTP {} для «{}»", status.as_u16(), query),
                    );
                    continue;
                }
                match resp.json::<GitHubSearchResponse>().await {
                    Ok(data) => {
                        let count = data.items.len();
                        for repo in data.items {
                            if repo.archived.unwrap_or(false) {
                                continue;
                            }
                            by_name.entry(repo.full_name.clone()).or_insert(repo);
                        }
                        sink.log(
                            LogLevel::Info,
                            "discover",
                            format!("GitHub «{}»: найдено {} репозиториев", query, count),
                        );
                    }
                    Err(e) => {
                        sink.log(
                            LogLevel::Warn,
                            "discover",
                            format!("Ошибка парсинга ответа GitHub Search: {}", e),
                        );
                    }
                }
            }
            Err(e) => {
                sink.log(
                    LogLevel::Warn,
                    "discover",
                    format!("Сетевая ошибка GitHub Search («{}»): {}", query, e),
                );
            }
        }
    }

    let mut repos: Vec<GitHubRepoItem> = by_name.into_values().collect();
    repos.sort_by(|a, b| {
        b.updated_at
            .as_deref()
            .unwrap_or("")
            .cmp(a.updated_at.as_deref().unwrap_or(""))
    });
    repos.truncate(20);
    repos
}

fn looks_like_sub_file(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".md")
        || lower.ends_with(".py")
        || lower.ends_with(".rs")
        || lower.ends_with(".go")
        || lower.ends_with(".sh")
        || lower.ends_with(".yml")
        || lower.ends_with(".yaml")
        || lower.ends_with(".json")
        || lower.starts_with("license")
        || lower == "requirements.txt"
    {
        return false;
    }
    lower.ends_with(".txt")
        || lower.contains("sub")
        || lower.contains("vless")
        || lower.contains("reality")
        || lower.contains("white")
        || lower.contains("xray")
        || lower.contains("config")
        || lower.contains("vpn")
        || lower.contains("all")
}

async fn inspect_repo_files(gh: &Client, repo: &GitHubRepoItem) -> RepoSummaryForLlm {
    let branch = repo
        .default_branch
        .clone()
        .unwrap_or_else(|| "main".to_string());
    let contents_url = format!("https://api.github.com/repos/{}/contents", repo.full_name);

    let mut candidate_files = Vec::new();
    let mut subdirs_to_check = Vec::new();

    if let Ok(resp) = gh.get(&contents_url).send().await {
        if resp.status().is_success() {
            if let Ok(entries) = resp.json::<Vec<GitHubContentEntry>>().await {
                for entry in entries {
                    if entry.entry_type == "file" && looks_like_sub_file(&entry.name) {
                        candidate_files.push(entry.path);
                    } else if entry.entry_type == "dir" {
                        let lower = entry.name.to_ascii_lowercase();
                        if matches!(
                            lower.as_str(),
                            "sub"
                                | "subs"
                                | "subscriptions"
                                | "configs"
                                | "config"
                                | "githubmirror"
                                | "splitted-by-protocol"
                                | "out"
                        ) {
                            subdirs_to_check.push(entry.path);
                        }
                    }
                }
            }
        }
    }

    // Check up to 2 relevant subdirectories for subscription files
    for dir in subdirs_to_check.into_iter().take(2) {
        let dir_url = format!(
            "https://api.github.com/repos/{}/contents/{}",
            repo.full_name, dir
        );
        if let Ok(resp) = gh.get(&dir_url).send().await {
            if resp.status().is_success() {
                if let Ok(entries) = resp.json::<Vec<GitHubContentEntry>>().await {
                    for entry in entries {
                        if entry.entry_type == "file" && looks_like_sub_file(&entry.name) {
                            candidate_files.push(entry.path);
                        }
                    }
                }
            }
        }
    }

    candidate_files.truncate(12);

    RepoSummaryForLlm {
        repo: repo.full_name.clone(),
        default_branch: branch,
        updated_at: repo.updated_at.clone().unwrap_or_default(),
        stars: repo.stargazers_count.unwrap_or(0),
        description: repo
            .description
            .clone()
            .unwrap_or_default()
            .chars()
            .take(180)
            .collect(),
        candidate_files,
    }
}

fn extract_json_object(raw: &str) -> &str {
    let trimmed = raw.trim();
    if let (Some(start), Some(end)) = (trimmed.find('{'), trimmed.rfind('}')) {
        if end >= start {
            return &trimmed[start..=end];
        }
    }
    trimmed
}

async fn filter_repos_with_llm(
    llm: &LlmConfig,
    repos: &[RepoSummaryForLlm],
    existing_sources: &[String],
    sink: &SharedSink,
) -> Result<Vec<LlmCandidateItem>> {
    let base = llm.base_url.trim().trim_end_matches('/');
    let endpoint = if base.ends_with("/chat/completions") {
        base.to_string()
    } else {
        format!("{}/chat/completions", base)
    };

    let model = if llm.model.trim().is_empty() {
        "gpt-6.1-sol"
    } else {
        llm.model.trim()
    };

    sink.log(
        LogLevel::Info,
        "discover",
        format!(
            "Отправка {} репозиториев в LLM ({} @ {})...",
            repos.len(),
            model,
            endpoint
        ),
    );

    let system_prompt = r#"You are a strict proxy/VPN subscription curator specializing in VLESS Reality, Xray, Shadowsocks, Trojan, and Hysteria2 configs for Russian whitelist bypass.
You will receive a JSON list of recently updated GitHub repositories along with their real `default_branch` and `candidate_files` paths, plus already-tracked `existing_sources`.

Your task:
1. Discard junk, empty, tutorial-only, client-app-only, or spam repositories.
2. Select ONLY repositories that actually publish active raw proxy subscription files (especially VLESS Reality / whitelist bypass / Russia-focused free VPN configs).
3. Construct exact `https://raw.githubusercontent.com/<repo>/<default_branch>/<file_path>` URLs using ONLY real paths present in `candidate_files` (never invent non-existent filenames).
4. Skip URLs already present in `existing_sources`.
5. Output STRICT valid JSON ONLY (no markdown, no explanation outside JSON) matching this schema:
{
  "sources": [
    {
      "repo": "owner/name",
      "raw_url": "https://raw.githubusercontent.com/owner/name/main/path/to/file.txt",
      "reason": "Brief Russian explanation why this source is relevant",
      "confidence": 0.9
    }
  ]
}
Return at most 15 high-quality raw URLs."#;

    let user_payload = json!({
        "existing_sources": existing_sources,
        "repositories": repos
    });

    let client = Client::builder()
        .timeout(Duration::from_secs(60))
        .user_agent("inxy-sub-manager/0.1")
        .build()?;

    let resp = client
        .post(&endpoint)
        .bearer_auth(llm.api_key.trim())
        .json(&json!({
            "model": model,
            "temperature": 0.2,
            "messages": [
                { "role": "system", "content": system_prompt },
                { "role": "user", "content": serde_json::to_string(&user_payload)? }
            ]
        }))
        .send()
        .await
        .with_context(|| format!("Ошибка обращения к LLM API {}", endpoint))?;

    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        return Err(anyhow!(
            "LLM API вернул HTTP {}: {}",
            status.as_u16(),
            body.chars().take(400).collect::<String>()
        ));
    }

    let parsed: LlmChatResponse = resp
        .json()
        .await
        .context("Не удалось разобрать ответ OpenAI-compatible API")?;

    let content = parsed
        .choices
        .into_iter()
        .next()
        .and_then(|c| c.message.content)
        .ok_or_else(|| anyhow!("LLM вернул пустой ответ"))?;

    let json_slice = extract_json_object(&content);
    let sources = match serde_json::from_str::<LlmDiscoveryPayload>(json_slice) {
        Ok(payload) => payload.sources,
        Err(first_err) => {
            // Fallback in case a model returns a bare JSON array instead of {"sources": [...]}
            let trimmed = content.trim();
            if let (Some(s), Some(e)) = (trimmed.find('['), trimmed.rfind(']')) {
                serde_json::from_str::<Vec<LlmCandidateItem>>(&trimmed[s..=e]).with_context(
                    || {
                        format!(
                            "LLM вернул невалидный JSON ({}): {}",
                            first_err,
                            json_slice.chars().take(300).collect::<String>()
                        )
                    },
                )?
            } else {
                return Err(first_err).with_context(|| {
                    format!(
                        "LLM вернул невалидный JSON: {}",
                        json_slice.chars().take(300).collect::<String>()
                    )
                });
            }
        }
    };

    Ok(sources)
}

pub async fn discover_candidates(
    sources_path: &Path,
    llm: &LlmConfig,
    sink: &SharedSink,
) -> Result<(usize, bool, Vec<DiscoveredSource>)> {
    let existing = read_lines_clean(sources_path).unwrap_or_default();
    let existing_set: HashSet<String> = existing.iter().cloned().collect();

    if llm.api_key.trim().is_empty() {
        sink.log(
            LogLevel::Warn,
            "discover",
            "LLM_API_KEY не задан — шаг нейросетевого поиска новых источников безопасно пропущен.",
        );
        return Ok((0, false, Vec::new()));
    }

    let gh = build_github_client(llm.github_token.as_deref())?;
    let repos = search_github_repositories(&gh, sink).await;
    let scanned_count = repos.len();

    if repos.is_empty() {
        sink.log(
            LogLevel::Warn,
            "discover",
            "GitHub Search API не вернул репозиториев (возможно, сработал rate limit).",
        );
        return Ok((0, false, Vec::new()));
    }

    sink.progress(
        "discover",
        0,
        repos.len(),
        "Сбор структуры файлов найденных репозиториев...",
        false,
    );

    let summaries: Vec<RepoSummaryForLlm> = stream::iter(repos)
        .map(|repo| {
            let gh = gh.clone();
            async move { inspect_repo_files(&gh, &repo).await }
        })
        .buffer_unordered(6)
        .collect()
        .await;

    let with_files: Vec<RepoSummaryForLlm> = summaries
        .into_iter()
        .filter(|r| !r.candidate_files.is_empty())
        .collect();

    if with_files.is_empty() {
        sink.log(
            LogLevel::Warn,
            "discover",
            "В найденных репозиториях не обнаружены файлы подписок.",
        );
        return Ok((scanned_count, false, Vec::new()));
    }

    let llm_items = filter_repos_with_llm(llm, &with_files, &existing, sink).await?;
    sink.log(
        LogLevel::Info,
        "discover",
        format!(
            "LLM предложила {} кандидатов. Проверка HTTP 200 и валидности конфигов...",
            llm_items.len()
        ),
    );

    let http_client = build_http_client(10)?;
    let mut dedup_urls = HashSet::new();
    let filtered_items: Vec<LlmCandidateItem> = llm_items
        .into_iter()
        .filter(|item| {
            let u = item.raw_url.trim();
            (u.starts_with("https://") || u.starts_with("http://"))
                && dedup_urls.insert(u.to_string())
        })
        .collect();

    let total_candidates = filtered_items.len();
    sink.progress(
        "discover",
        0,
        total_candidates,
        format!("Валидация {} найденных ссылок...", total_candidates),
        false,
    );

    let verified: Vec<DiscoveredSource> = stream::iter(filtered_items)
        .map(|item| {
            let client = http_client.clone();
            let already_exists = existing_set.contains(item.raw_url.trim());
            let sink = sink.clone();
            async move {
                let raw_url = item.raw_url.trim().to_string();
                let check = check_source_url(&client, &raw_url).await;
                if check.ok {
                    sink.log(
                        LogLevel::Success,
                        "discover",
                        format!(
                            "Валидный источник: {} ({} ключей) — {}",
                            item.repo, check.valid_nodes, raw_url
                        ),
                    );
                } else {
                    sink.log(
                        LogLevel::Dropped,
                        "discover",
                        format!(
                            "Отклонён кандидат {} — {}",
                            raw_url,
                            check.error.as_deref().unwrap_or("invalid")
                        ),
                    );
                }
                DiscoveredSource {
                    repo: item.repo,
                    raw_url,
                    reason: item.reason,
                    confidence: item.confidence.clamp(0.0, 1.0),
                    verified: check.ok,
                    status_code: check.status_code,
                    valid_nodes: check.valid_nodes,
                    already_exists,
                    error: check.error,
                }
            }
        })
        .buffer_unordered(8)
        .collect()
        .await;

    sink.progress(
        "discover",
        total_candidates,
        total_candidates,
        "Поиск новых источников завершён",
        true,
    );

    Ok((scanned_count, true, verified))
}

pub async fn discover_and_sync_sources(
    sources_path: &Path,
    llm: &LlmConfig,
    prune_dead: bool,
    sink: &SharedSink,
) -> Result<DiscoveryReport> {
    let existing = read_lines_clean(sources_path).unwrap_or_default();
    let (scanned, llm_used, candidates) = discover_candidates(sources_path, llm, sink).await?;

    let mut updated_urls: Vec<String> = Vec::new();
    let mut removed_dead_urls: Vec<String> = Vec::new();

    if prune_dead && !existing.is_empty() {
        sink.log(
            LogLevel::Info,
            "discover",
            format!("Проверка {} существующих источников на живость...", existing.len()),
        );
        let client = build_http_client(10)?;
        let checks: Vec<_> = stream::iter(existing.iter().cloned())
            .map(|url| {
                let c = client.clone();
                async move { check_source_url(&c, &url).await }
            })
            .buffer_unordered(8)
            .collect()
            .await;

        let any_alive = checks.iter().any(|r| r.ok);
        for res in checks {
            if res.ok {
                updated_urls.push(res.url);
            } else if any_alive {
                // Only prune dead sources when network connectivity is confirmed by at least 1 alive source
                sink.log(
                    LogLevel::Warn,
                    "discover",
                    format!(
                        "Удалён мёртвый источник ({}): {}",
                        res.error.as_deref().unwrap_or("dead"),
                        res.url
                    ),
                );
                removed_dead_urls.push(res.url);
            } else {
                // Preserve existing list if offline / global outage
                updated_urls.push(res.url);
            }
        }
    } else {
        updated_urls.extend(existing);
    }

    let mut seen: HashSet<String> = updated_urls.iter().cloned().collect();
    let mut added_urls = Vec::new();

    for cand in &candidates {
        if cand.verified && seen.insert(cand.raw_url.clone()) {
            updated_urls.push(cand.raw_url.clone());
            added_urls.push(cand.raw_url.clone());
        }
    }

    if !added_urls.is_empty() || !removed_dead_urls.is_empty() {
        write_sources(sources_path, &updated_urls)?;
        sink.log(
            LogLevel::Success,
            "discover",
            format!(
                "sources.txt обновлён: +{} новых, -{} мёртвых (всего {})",
                added_urls.len(),
                removed_dead_urls.len(),
                updated_urls.len()
            ),
        );
    }

    Ok(DiscoveryReport {
        github_repos_scanned: scanned,
        llm_used,
        candidates,
        added_urls,
        removed_dead_urls,
        total_sources_after: updated_urls.len(),
    })
}
