use anyhow::{Context, Result};
use std::collections::HashSet;
use std::fs;
use std::path::Path;

pub fn read_lines_clean(path: &Path) -> Result<Vec<String>> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let content = fs::read_to_string(path)
        .with_context(|| format!("Failed to read file {}", path.display()))?;
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        // Strip inline comments separated by whitespace
        let value = trimmed
            .split_whitespace()
            .next()
            .unwrap_or("")
            .trim()
            .to_string();
        if value.is_empty() || value.starts_with('#') {
            continue;
        }
        if seen.insert(value.clone()) {
            result.push(value);
        }
    }
    Ok(result)
}

pub fn write_sources(path: &Path, urls: &[String]) -> Result<()> {
    let mut seen = HashSet::new();
    let mut lines = vec![
        "# Список raw-источников подписок (поддерживаются plaintext и Base64)".to_string(),
        "# Комментарии начинаются с #".to_string(),
        String::new(),
    ];
    for url in urls {
        let clean = url.trim();
        if clean.is_empty() || clean.starts_with('#') {
            continue;
        }
        if seen.insert(clean.to_string()) {
            lines.push(clean.to_string());
        }
    }
    lines.push(String::new());
    write_atomic(path, &lines.join("\n"))
}

pub fn read_whitelist(path: &Path) -> Result<Vec<String>> {
    let raw = read_lines_clean(path)?;
    let mut seen = HashSet::new();
    let mut domains = Vec::new();
    for item in raw {
        let norm = normalize_domain(&item);
        if !norm.is_empty() && seen.insert(norm.clone()) {
            domains.push(norm);
        }
    }
    Ok(domains)
}

pub fn write_whitelist(path: &Path, domains: &[String]) -> Result<()> {
    let mut seen = HashSet::new();
    let mut lines = vec![
        "# Разрешённые SNI / Host домены для режима --whitelist (обход белых списков)".to_string(),
        "# Сопоставление поддерживает поддомены: vk.com совпадает с api.vk.com".to_string(),
        String::new(),
    ];
    for domain in domains {
        let norm = normalize_domain(domain);
        if !norm.is_empty() && seen.insert(norm.clone()) {
            lines.push(norm);
        }
    }
    lines.push(String::new());
    write_atomic(path, &lines.join("\n"))
}

pub fn normalize_domain(input: &str) -> String {
    let mut s = input.trim().to_ascii_lowercase();
    if let Some(stripped) = s.strip_prefix("https://") {
        s = stripped.to_string();
    } else if let Some(stripped) = s.strip_prefix("http://") {
        s = stripped.to_string();
    }
    if let Some((host, _)) = s.split_once('/') {
        s = host.to_string();
    }
    if let Some((host, _)) = s.split_once(':') {
        s = host.to_string();
    }
    s = s.trim_start_matches("*.").trim_matches('.').to_string();
    s
}

pub fn write_atomic(path: &Path, content: &str) -> Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .with_context(|| format!("Failed to create directory {}", parent.display()))?;
        }
    }
    let tmp_name = format!(
        ".{}.tmp",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("file")
    );
    let tmp_path = path.with_file_name(tmp_name);
    fs::write(&tmp_path, content)
        .with_context(|| format!("Failed to write temp file {}", tmp_path.display()))?;
    if path.exists() {
        // On Windows, fs::rename fails if destination exists in some edge cases; replace safely
        let _ = fs::remove_file(path);
    }
    fs::rename(&tmp_path, path)
        .with_context(|| format!("Failed to move {} to {}", tmp_path.display(), path.display()))?;
    Ok(())
}
