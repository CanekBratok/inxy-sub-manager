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
    "free vless russia",
    "vless whitelist",
    "xray vless subscription",
];

const GITVERSE_SEARCH_QUERIES: &[&str] = &["vless", "reality", "whitelist", "xray"];

const GITLAB_SEARCH_QUERIES: &[&str] = &["vless", "vless reality", "xray subscription"];

const CODEBERG_SEARCH_QUERIES: &[&str] = &["vless", "xray"];

/// Открытые веб-превью Telegram-каналов (t.me/s/...) и публичные VLESS-агрегаторы вне GitHub
const PUBLIC_WEB_VLESS_SEEDS: &[(&str, &str, &str)] = &[
    (
        "telegram",
        "t.me/s/vlessconfig",
        "https://t.me/s/vlessconfig",
    ),
    (
        "telegram",
        "t.me/s/vless_keys_free",
        "https://t.me/s/vless_keys_free",
    ),
    (
        "telegram",
        "t.me/s/free_vless_ru",
        "https://t.me/s/free_vless_ru",
    ),
    (
        "telegram",
        "t.me/s/v2ray_free_conf",
        "https://t.me/s/v2ray_free_conf",
    ),
    (
        "telegram",
        "t.me/s/PrivateVPNs",
        "https://t.me/s/PrivateVPNs",
    ),
    (
        "telegram",
        "t.me/s/DirectVPN",
        "https://t.me/s/DirectVPN",
    ),
];

// --- GitHub API structs ---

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
struct GenericContentEntry {
    name: String,
    path: String,
    #[serde(rename = "type")]
    entry_type: String,
}

// --- GitVerse API structs ---

#[derive(Debug, Deserialize)]
struct GitVerseSearchResponse {
    #[serde(default)]
    data: Vec<GitVerseRepoItem>,
}

#[derive(Debug, Deserialize, Clone)]
struct GitVerseRepoItem {
    #[serde(rename = "fullName")]
    full_name: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(rename = "updatedAt", default)]
    updated_at: Option<String>,
    #[serde(rename = "starsNum", default)]
    stars_num: Option<u64>,
    #[serde(rename = "isArchived", default)]
    is_archived: Option<bool>,
    #[serde(rename = "isPrivate", default)]
    is_private: Option<bool>,
}

#[derive(Debug, Deserialize)]
struct GitVerseRepoMeta {
    #[serde(default)]
    default_branch: Option<String>,
}

// --- GitLab API structs ---

#[derive(Debug, Deserialize, Clone)]
struct GitLabProjectItem {
    id: u64,
    path_with_namespace: String,
    description: Option<String>,
    default_branch: Option<String>,
    last_activity_at: Option<String>,
    star_count: Option<u64>,
    archived: Option<bool>,
}

#[derive(Debug, Deserialize)]
struct GitLabTreeEntry {
    name: String,
    path: String,
    #[serde(rename = "type")]
    entry_type: String,
}

// --- Codeberg (Gitea) API structs ---

#[derive(Debug, Deserialize)]
struct CodebergSearchResponse {
    #[serde(default)]
    data: Vec<CodebergRepoItem>,
}

#[derive(Debug, Deserialize, Clone)]
struct CodebergRepoItem {
    full_name: String,
    description: Option<String>,
    default_branch: Option<String>,
    updated_at: Option<String>,
    stars_count: Option<u64>,
    archived: Option<bool>,
}

// --- Unified LLM summary ---

#[derive(Debug, Serialize)]
struct RepoSummaryForLlm {
    platform: String,
    repo: String,
    default_branch: String,
    raw_url_prefix: String,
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
    #[serde(default)]
    platform: String,
    repo: String,
    raw_url: String,
    #[serde(default)]
    reason: String,
    #[serde(default = "default_confidence")]
    confidence: f32,
}

fn default_confidence() -> f32 {
    0.75
}

#[derive(Debug, Deserialize)]
struct ModelsListResponse {
    data: Vec<ModelEntry>,
}

#[derive(Debug, Deserialize)]
struct ModelEntry {
    id: String,
}

pub fn infer_platform_from_url(url: &str) -> String {
    let lower = url.to_ascii_lowercase();
    if lower.contains("githubusercontent.com") || lower.contains("github.com") {
        "github".to_string()
    } else if lower.contains("gitverse.ru") {
        "gitverse".to_string()
    } else if lower.contains("gitlab.com") || lower.contains("gitlab.") {
        "gitlab".to_string()
    } else if lower.contains("codeberg.org") {
        "codeberg".to_string()
    } else if lower.contains("t.me/") || lower.contains("telegram.me/") {
        "telegram".to_string()
    } else {
        "web".to_string()
    }
}

pub async fn fetch_llm_models(base_url: &str, api_key: &str) -> Result<Vec<String>> {
    if api_key.trim().is_empty() {
        return Err(anyhow!("Укажите LLM_API_KEY для получения списка моделей"));
    }
    let client = Client::builder()
        .timeout(Duration::from_secs(15))
        .user_agent("inxy-sub-manager/0.2")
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
        .timeout(Duration::from_secs(12))
        .user_agent("inxy-sub-manager/0.2")
        .default_headers(headers)
        .build()?;
    Ok(client)
}

fn build_generic_api_client() -> Result<Client> {
    let client = Client::builder()
        .timeout(Duration::from_secs(12))
        .user_agent("inxy-sub-manager/0.2 (+https://github.com)")
        .build()?;
    Ok(client)
}

fn looks_like_sub_file(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    if lower.starts_with('.')
        || lower.starts_with("license")
        || lower == "requirements.txt"
        || lower == "robots.txt"
        || lower == "readme.txt"
        || lower == "cmakelists.txt"
    {
        return false;
    }

    let bad_exts = [
        ".md", ".py", ".rs", ".go", ".sh", ".bat", ".ps1", ".yml", ".yaml", ".json", ".toml",
        ".js", ".ts", ".tsx", ".jsx", ".css", ".html", ".apk", ".exe", ".zip", ".tar", ".gz",
        ".png", ".jpg", ".jpeg", ".gif", ".svg", ".ico", ".pdf", ".lock", ".c", ".cpp", ".h",
    ];
    if bad_exts.iter().any(|ext| lower.ends_with(ext)) {
        return false;
    }

    if lower.ends_with(".txt") || lower.ends_with(".sub") || lower.ends_with(".list") {
        return true;
    }

    // Also allow extensionless subscription files commonly used on GitVerse / GitLab / GitHub
    !lower.contains('.')
        && (lower.contains("vless")
            || lower.contains("sub")
            || lower.contains("reality")
            || lower.contains("white")
            || lower.contains("xray")
            || lower.contains("vpn")
            || lower.contains("config")
            || lower.contains("key")
            || lower.contains("new_file")
            || lower.contains("all")
            || lower.contains("mix"))
}

fn is_interesting_subdir(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "sub"
            | "subs"
            | "subscriptions"
            | "configs"
            | "config"
            | "githubmirror"
            | "splitted-by-protocol"
            | "protocols"
            | "vless"
            | "out"
            | "output"
            | "data"
            | "public"
    )
}

// --- 1. GitHub Discovery ---

async fn discover_github_summaries(gh: &Client, sink: &SharedSink) -> Vec<RepoSummaryForLlm> {
    let mut by_name: HashMap<String, GitHubRepoItem> = HashMap::new();

    for query in GITHUB_SEARCH_QUERIES {
        let url = format!(
            "https://api.github.com/search/repositories?q={}&sort=updated&order=desc&per_page=8",
            url::form_urlencoded::byte_serialize(query.as_bytes()).collect::<String>()
        );

        match gh.get(&url).send().await {
            Ok(resp) if resp.status().is_success() => {
                if let Ok(data) = resp.json::<GitHubSearchResponse>().await {
                    let count = data.items.len();
                    for repo in data.items {
                        if !repo.archived.unwrap_or(false) {
                            by_name.entry(repo.full_name.clone()).or_insert(repo);
                        }
                    }
                    sink.log(
                        LogLevel::Info,
                        "discover",
                        format!("[GitHub] «{}»: найдено {} репо", query, count),
                    );
                }
            }
            Ok(resp) => {
                sink.log(
                    LogLevel::Warn,
                    "discover",
                    format!("[GitHub] HTTP {} для «{}»", resp.status().as_u16(), query),
                );
            }
            Err(e) => {
                sink.log(
                    LogLevel::Warn,
                    "discover",
                    format!("[GitHub] Ошибка запроса «{}»: {}", query, e),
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
    repos.truncate(14);

    stream::iter(repos)
        .map(|repo| {
            let gh = gh.clone();
            async move { inspect_github_repo(&gh, &repo).await }
        })
        .buffer_unordered(6)
        .filter(|s| futures::future::ready(!s.candidate_files.is_empty()))
        .collect()
        .await
}

async fn inspect_github_repo(gh: &Client, repo: &GitHubRepoItem) -> RepoSummaryForLlm {
    let branch = repo
        .default_branch
        .clone()
        .unwrap_or_else(|| "main".to_string());
    let contents_url = format!("https://api.github.com/repos/{}/contents", repo.full_name);

    let mut candidate_files = Vec::new();
    let mut subdirs = Vec::new();

    if let Ok(resp) = gh.get(&contents_url).send().await {
        if resp.status().is_success() {
            if let Ok(entries) = resp.json::<Vec<GenericContentEntry>>().await {
                for entry in entries {
                    if entry.entry_type == "file" && looks_like_sub_file(&entry.name) {
                        candidate_files.push(entry.path);
                    } else if entry.entry_type == "dir" && is_interesting_subdir(&entry.name) {
                        subdirs.push(entry.path);
                    }
                }
            }
        }
    }

    for dir in subdirs.into_iter().take(2) {
        let dir_url = format!(
            "https://api.github.com/repos/{}/contents/{}",
            repo.full_name, dir
        );
        if let Ok(resp) = gh.get(&dir_url).send().await {
            if resp.status().is_success() {
                if let Ok(entries) = resp.json::<Vec<GenericContentEntry>>().await {
                    for entry in entries {
                        if entry.entry_type == "file" && looks_like_sub_file(&entry.name) {
                            candidate_files.push(entry.path);
                        }
                    }
                }
            }
        }
    }

    candidate_files.truncate(10);
    RepoSummaryForLlm {
        platform: "github".to_string(),
        raw_url_prefix: format!(
            "https://raw.githubusercontent.com/{}/{}/",
            repo.full_name, branch
        ),
        repo: repo.full_name.clone(),
        default_branch: branch,
        updated_at: repo.updated_at.clone().unwrap_or_default(),
        stars: repo.stargazers_count.unwrap_or(0),
        description: repo
            .description
            .clone()
            .unwrap_or_default()
            .chars()
            .take(160)
            .collect(),
        candidate_files,
    }
}

// --- 2. GitVerse Discovery (gitverse.ru) ---

async fn discover_gitverse_summaries(client: &Client, sink: &SharedSink) -> Vec<RepoSummaryForLlm> {
    let mut by_name: HashMap<String, GitVerseRepoItem> = HashMap::new();

    for query in GITVERSE_SEARCH_QUERIES {
        let url = format!(
            "https://gitverse.ru/api/repos/search?q={}&limit=10",
            url::form_urlencoded::byte_serialize(query.as_bytes()).collect::<String>()
        );

        match client.get(&url).send().await {
            Ok(resp) if resp.status().is_success() => {
                if let Ok(data) = resp.json::<GitVerseSearchResponse>().await {
                    let count = data.data.len();
                    for repo in data.data {
                        if !repo.is_archived.unwrap_or(false)
                            && !repo.is_private.unwrap_or(false)
                            && repo.full_name.contains('/')
                        {
                            by_name.entry(repo.full_name.clone()).or_insert(repo);
                        }
                    }
                    sink.log(
                        LogLevel::Info,
                        "discover",
                        format!("[GitVerse] «{}»: найдено {} репо", query, count),
                    );
                }
            }
            Ok(resp) => {
                sink.log(
                    LogLevel::Warn,
                    "discover",
                    format!("[GitVerse] HTTP {} для «{}»", resp.status().as_u16(), query),
                );
            }
            Err(e) => {
                sink.log(
                    LogLevel::Warn,
                    "discover",
                    format!("[GitVerse] Ошибка «{}»: {}", query, e),
                );
            }
        }
    }

    let mut repos: Vec<GitVerseRepoItem> = by_name.into_values().collect();
    repos.sort_by(|a, b| {
        b.updated_at
            .as_deref()
            .unwrap_or("")
            .cmp(a.updated_at.as_deref().unwrap_or(""))
    });
    repos.truncate(12);

    stream::iter(repos)
        .map(|repo| {
            let client = client.clone();
            async move { inspect_gitverse_repo(&client, &repo).await }
        })
        .buffer_unordered(6)
        .filter(|s| futures::future::ready(!s.candidate_files.is_empty()))
        .collect()
        .await
}

async fn inspect_gitverse_repo(client: &Client, repo: &GitVerseRepoItem) -> RepoSummaryForLlm {
    let meta_url = format!("https://gitverse.ru/api/repos/{}", repo.full_name);
    let branch = match client.get(&meta_url).send().await {
        Ok(resp) if resp.status().is_success() => resp
            .json::<GitVerseRepoMeta>()
            .await
            .ok()
            .and_then(|m| m.default_branch)
            .filter(|b| !b.is_empty())
            .unwrap_or_else(|| "master".to_string()),
        _ => "master".to_string(),
    };

    let contents_url = format!("https://gitverse.ru/api/repos/{}/contents", repo.full_name);
    let mut candidate_files = Vec::new();
    let mut subdirs = Vec::new();

    if let Ok(resp) = client.get(&contents_url).send().await {
        if resp.status().is_success() {
            if let Ok(entries) = resp.json::<Vec<GenericContentEntry>>().await {
                for entry in entries {
                    if entry.entry_type == "file" && looks_like_sub_file(&entry.name) {
                        candidate_files.push(entry.path);
                    } else if entry.entry_type == "dir" && is_interesting_subdir(&entry.name) {
                        subdirs.push(entry.path);
                    }
                }
            }
        }
    }

    for dir in subdirs.into_iter().take(2) {
        let dir_url = format!(
            "https://gitverse.ru/api/repos/{}/contents/{}",
            repo.full_name, dir
        );
        if let Ok(resp) = client.get(&dir_url).send().await {
            if resp.status().is_success() {
                if let Ok(entries) = resp.json::<Vec<GenericContentEntry>>().await {
                    for entry in entries {
                        if entry.entry_type == "file" && looks_like_sub_file(&entry.name) {
                            candidate_files.push(entry.path);
                        }
                    }
                }
            }
        }
    }

    candidate_files.truncate(10);
    RepoSummaryForLlm {
        platform: "gitverse".to_string(),
        raw_url_prefix: format!(
            "https://gitverse.ru/api/repos/{}/raw/branch/{}/",
            repo.full_name, branch
        ),
        repo: repo.full_name.clone(),
        default_branch: branch,
        updated_at: repo.updated_at.clone().unwrap_or_default(),
        stars: repo.stars_num.unwrap_or(0),
        description: repo
            .description
            .clone()
            .unwrap_or_default()
            .chars()
            .take(160)
            .collect(),
        candidate_files,
    }
}

// --- 3. GitLab Discovery (gitlab.com) ---

async fn discover_gitlab_summaries(client: &Client, sink: &SharedSink) -> Vec<RepoSummaryForLlm> {
    let mut by_name: HashMap<String, GitLabProjectItem> = HashMap::new();

    for query in GITLAB_SEARCH_QUERIES {
        let url = format!(
            "https://gitlab.com/api/v4/projects?search={}&order_by=last_activity_at&per_page=8",
            url::form_urlencoded::byte_serialize(query.as_bytes()).collect::<String>()
        );

        match client.get(&url).send().await {
            Ok(resp) if resp.status().is_success() => {
                if let Ok(items) = resp.json::<Vec<GitLabProjectItem>>().await {
                    let count = items.len();
                    for item in items {
                        if !item.archived.unwrap_or(false) {
                            by_name
                                .entry(item.path_with_namespace.clone())
                                .or_insert(item);
                        }
                    }
                    sink.log(
                        LogLevel::Info,
                        "discover",
                        format!("[GitLab] «{}»: найдено {} репо", query, count),
                    );
                }
            }
            Ok(resp) => {
                sink.log(
                    LogLevel::Warn,
                    "discover",
                    format!("[GitLab] HTTP {} для «{}»", resp.status().as_u16(), query),
                );
            }
            Err(e) => {
                sink.log(
                    LogLevel::Warn,
                    "discover",
                    format!("[GitLab] Ошибка «{}»: {}", query, e),
                );
            }
        }
    }

    let mut repos: Vec<GitLabProjectItem> = by_name.into_values().collect();
    repos.sort_by(|a, b| {
        b.last_activity_at
            .as_deref()
            .unwrap_or("")
            .cmp(a.last_activity_at.as_deref().unwrap_or(""))
    });
    repos.truncate(10);

    stream::iter(repos)
        .map(|repo| {
            let client = client.clone();
            async move { inspect_gitlab_repo(&client, &repo).await }
        })
        .buffer_unordered(5)
        .filter(|s| futures::future::ready(!s.candidate_files.is_empty()))
        .collect()
        .await
}

async fn inspect_gitlab_repo(client: &Client, repo: &GitLabProjectItem) -> RepoSummaryForLlm {
    let branch = repo
        .default_branch
        .clone()
        .filter(|b| !b.is_empty())
        .unwrap_or_else(|| "main".to_string());

    let tree_url = format!(
        "https://gitlab.com/api/v4/projects/{}/repository/tree?recursive=true&per_page=60",
        repo.id
    );
    let mut candidate_files = Vec::new();
    if let Ok(resp) = client.get(&tree_url).send().await {
        if resp.status().is_success() {
            if let Ok(entries) = resp.json::<Vec<GitLabTreeEntry>>().await {
                for entry in entries {
                    if entry.entry_type == "blob" && looks_like_sub_file(&entry.name) {
                        candidate_files.push(entry.path);
                    }
                }
            }
        }
    }

    candidate_files.truncate(10);
    RepoSummaryForLlm {
        platform: "gitlab".to_string(),
        raw_url_prefix: format!(
            "https://gitlab.com/{}/-/raw/{}/",
            repo.path_with_namespace, branch
        ),
        repo: repo.path_with_namespace.clone(),
        default_branch: branch,
        updated_at: repo.last_activity_at.clone().unwrap_or_default(),
        stars: repo.star_count.unwrap_or(0),
        description: repo
            .description
            .clone()
            .unwrap_or_default()
            .chars()
            .take(160)
            .collect(),
        candidate_files,
    }
}

// --- 4. Codeberg Discovery (codeberg.org) ---

async fn discover_codeberg_summaries(client: &Client, sink: &SharedSink) -> Vec<RepoSummaryForLlm> {
    let mut by_name: HashMap<String, CodebergRepoItem> = HashMap::new();

    for query in CODEBERG_SEARCH_QUERIES {
        let url = format!(
            "https://codeberg.org/api/v1/repos/search?q={}&sort=updated&limit=6",
            url::form_urlencoded::byte_serialize(query.as_bytes()).collect::<String>()
        );

        match client.get(&url).send().await {
            Ok(resp) if resp.status().is_success() => {
                if let Ok(data) = resp.json::<CodebergSearchResponse>().await {
                    let count = data.data.len();
                    for repo in data.data {
                        if !repo.archived.unwrap_or(false) {
                            by_name.entry(repo.full_name.clone()).or_insert(repo);
                        }
                    }
                    sink.log(
                        LogLevel::Info,
                        "discover",
                        format!("[Codeberg] «{}»: найдено {} репо", query, count),
                    );
                }
            }
            Ok(resp) => {
                sink.log(
                    LogLevel::Info,
                    "discover",
                    format!(
                        "[Codeberg] Пропущен (HTTP {} для «{}»)",
                        resp.status().as_u16(),
                        query
                    ),
                );
                break;
            }
            Err(_) => break,
        }
    }

    let mut repos: Vec<CodebergRepoItem> = by_name.into_values().collect();
    repos.truncate(6);

    stream::iter(repos)
        .map(|repo| {
            let client = client.clone();
            async move { inspect_codeberg_repo(&client, &repo).await }
        })
        .buffer_unordered(4)
        .filter(|s| futures::future::ready(!s.candidate_files.is_empty()))
        .collect()
        .await
}

async fn inspect_codeberg_repo(client: &Client, repo: &CodebergRepoItem) -> RepoSummaryForLlm {
    let branch = repo
        .default_branch
        .clone()
        .filter(|b| !b.is_empty())
        .unwrap_or_else(|| "main".to_string());
    let contents_url = format!("https://codeberg.org/api/v1/repos/{}/contents", repo.full_name);

    let mut candidate_files = Vec::new();
    if let Ok(resp) = client.get(&contents_url).send().await {
        if resp.status().is_success() {
            if let Ok(entries) = resp.json::<Vec<GenericContentEntry>>().await {
                for entry in entries {
                    if entry.entry_type == "file" && looks_like_sub_file(&entry.name) {
                        candidate_files.push(entry.path);
                    }
                }
            }
        }
    }

    candidate_files.truncate(8);
    RepoSummaryForLlm {
        platform: "codeberg".to_string(),
        raw_url_prefix: format!(
            "https://codeberg.org/{}/raw/branch/{}/",
            repo.full_name, branch
        ),
        repo: repo.full_name.clone(),
        default_branch: branch,
        updated_at: repo.updated_at.clone().unwrap_or_default(),
        stars: repo.stars_count.unwrap_or(0),
        description: repo
            .description
            .clone()
            .unwrap_or_default()
            .chars()
            .take(160)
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
            "Отправка {} репозиториев (GitHub/GitVerse/GitLab/Codeberg) в LLM ({} @ {})...",
            repos.len(),
            model,
            endpoint
        ),
    );

    let system_prompt = r#"You are a strict VLESS / VLESS Reality proxy subscription curator focused on fast European/Russian whitelist-bypass configs (low latency, fresh VLESS subscriptions).
You receive a JSON list of recently updated repositories from MULTIPLE platforms (github, gitverse, gitlab, codeberg), each with its exact `platform`, `raw_url_prefix`, and real `candidate_files`, plus `existing_sources`.

Your task:
1. Discard junk, installer scripts, client apps, documentation-only, or spam repos.
2. STRONGLY PRIORITIZE sources that publish VLESS / VLESS Reality subscriptions (especially Russia/Europe/whitelist-bypass lists), and include diverse platforms (GitVerse, GitLab, Codeberg AND GitHub).
3. Construct exact raw URLs by concatenating `raw_url_prefix` + a real file path from `candidate_files` (NEVER invent filenames that are not in `candidate_files`).
4. Skip URLs already present in `existing_sources`.
5. Output STRICT valid JSON ONLY (no markdown fences, no commentary outside JSON):
{
  "sources": [
    {
      "platform": "gitverse",
      "repo": "owner/name",
      "raw_url": "https://gitverse.ru/api/repos/owner/name/raw/branch/master/vless.txt",
      "reason": "Краткое описание на русском (фокус на VLESS/Reality и свежесть)",
      "confidence": 0.92
    }
  ]
}
Return up to 20 best raw URLs across all available platforms."#;

    let user_payload = json!({
        "existing_sources": existing_sources,
        "repositories": repos
    });

    let client = Client::builder()
        .timeout(Duration::from_secs(60))
        .user_agent("inxy-sub-manager/0.2")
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
    let api_client = build_generic_api_client()?;

    sink.progress(
        "discover",
        0,
        4,
        "Мульти-поиск VLESS: GitHub + GitVerse + GitLab + Codeberg...",
        false,
    );

    let (gh_repos, gv_repos, gl_repos, cb_repos) = tokio::join!(
        discover_github_summaries(&gh, sink),
        discover_gitverse_summaries(&api_client, sink),
        discover_gitlab_summaries(&api_client, sink),
        discover_codeberg_summaries(&api_client, sink),
    );

    sink.log(
        LogLevel::Info,
        "discover",
        format!(
            "Найдено репо с файлами: GitHub={}, GitVerse={}, GitLab={}, Codeberg={}",
            gh_repos.len(),
            gv_repos.len(),
            gl_repos.len(),
            cb_repos.len()
        ),
    );

    let mut all_summaries = Vec::new();
    all_summaries.extend(gv_repos);
    all_summaries.extend(gl_repos);
    all_summaries.extend(cb_repos);
    all_summaries.extend(gh_repos);

    let scanned_count = all_summaries.len();
    let mut llm_items = if !all_summaries.is_empty() {
        filter_repos_with_llm(llm, &all_summaries, &existing, sink).await?
    } else {
        Vec::new()
    };

    // Also include public Telegram web-preview VLESS channels not yet in sources.txt
    for (platform, label, url) in PUBLIC_WEB_VLESS_SEEDS {
        if !existing_set.contains(*url) {
            llm_items.push(LlmCandidateItem {
                platform: (*platform).to_string(),
                repo: (*label).to_string(),
                raw_url: (*url).to_string(),
                reason: "Публичный Telegram-канал с регулярными VLESS ключами (t.me/s)".to_string(),
                confidence: 0.85,
            });
        }
    }

    sink.log(
        LogLevel::Info,
        "discover",
        format!(
            "Проверка HTTP 200 и VLESS-конфигов для {} кандидатов со всех площадок...",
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
        2,
        4,
        format!("Валидация {} найденных ссылок...", total_candidates),
        false,
    );

    let mut verified: Vec<DiscoveredSource> = stream::iter(filtered_items)
        .map(|item| {
            let client = http_client.clone();
            let already_exists = existing_set.contains(item.raw_url.trim());
            let sink = sink.clone();
            async move {
                let raw_url = item.raw_url.trim().to_string();
                let platform = if item.platform.trim().is_empty() {
                    infer_platform_from_url(&raw_url)
                } else {
                    item.platform.trim().to_ascii_lowercase()
                };
                let check = check_source_url(&client, &raw_url).await;
                if check.ok {
                    sink.log(
                        LogLevel::Success,
                        "discover",
                        format!(
                            "[{}] Валидный источник: {} ({} ключей, VLESS: {}) — {}",
                            platform.to_uppercase(),
                            item.repo,
                            check.valid_nodes,
                            check.vless_nodes,
                            raw_url
                        ),
                    );
                } else {
                    sink.log(
                        LogLevel::Dropped,
                        "discover",
                        format!(
                            "[{}] Отклонён {} — {}",
                            platform.to_uppercase(),
                            raw_url,
                            check.error.as_deref().unwrap_or("invalid")
                        ),
                    );
                }
                DiscoveredSource {
                    platform,
                    repo: item.repo,
                    raw_url,
                    reason: item.reason,
                    confidence: item.confidence.clamp(0.0, 1.0),
                    verified: check.ok,
                    status_code: check.status_code,
                    valid_nodes: check.valid_nodes,
                    vless_nodes: check.vless_nodes,
                    already_exists,
                    error: check.error,
                }
            }
        })
        .buffer_unordered(10)
        .collect()
        .await;

    // Sort: verified first, then highest VLESS count, then highest confidence
    verified.sort_by(|a, b| {
        b.verified
            .cmp(&a.verified)
            .then_with(|| b.vless_nodes.cmp(&a.vless_nodes))
            .then_with(|| b.valid_nodes.cmp(&a.valid_nodes))
    });

    sink.progress(
        "discover",
        4,
        4,
        "Мульти-поиск источников завершён",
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
