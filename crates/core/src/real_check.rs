use crate::events::{LogLevel, SharedSink};
use crate::models::{NodeParams, Protocol, ProxyNode};
use futures::stream::{self, StreamExt};
use serde_json::{json, Map, Value};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::net::TcpStream;
use tokio::process::Command;
use tokio::sync::Semaphore;

const TEST_URL: &str = "https://www.gstatic.com/generate_204";
static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RealEngineKind {
    Xray,
    SingBox,
}

impl RealEngineKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            RealEngineKind::Xray => "xray",
            RealEngineKind::SingBox => "sing-box",
        }
    }
}

#[derive(Debug, Clone)]
pub struct DetectedEngines {
    pub xray: Option<PathBuf>,
    pub singbox: Option<PathBuf>,
}

impl DetectedEngines {
    pub fn detect(work_dir: &Path, xray_override: Option<&str>, singbox_override: Option<&str>) -> Self {
        let xray = find_binary(work_dir, xray_override, &["xray", "xray.exe"]);
        let singbox = find_binary(work_dir, singbox_override, &["sing-box", "sing-box.exe"]);
        Self { xray, singbox }
    }

    pub fn any_available(&self) -> bool {
        self.xray.is_some() || self.singbox.is_some()
    }

    pub fn select_for(&self, node: &ProxyNode) -> Option<(RealEngineKind, PathBuf)> {
        match node.protocol {
            // Hysteria2 requires sing-box
            Protocol::Hysteria2 => self
                .singbox
                .clone()
                .map(|p| (RealEngineKind::SingBox, p)),
            // Plain VLESS without TLS is rejected by Xray 26+, prefer sing-box when available
            Protocol::Vless if !node.uses_tls() => self
                .singbox
                .clone()
                .map(|p| (RealEngineKind::SingBox, p))
                .or_else(|| self.xray.clone().map(|p| (RealEngineKind::Xray, p))),
            // XHTTP / SplitHTTP works best on xray-core if available
            Protocol::Vless
                if matches!(
                    node.transport.as_deref(),
                    Some("xhttp") | Some("splithttp")
                ) =>
            {
                self.xray
                    .clone()
                    .map(|p| (RealEngineKind::Xray, p))
                    .or_else(|| self.singbox.clone().map(|p| (RealEngineKind::SingBox, p)))
            }
            _ => self
                .xray
                .clone()
                .map(|p| (RealEngineKind::Xray, p))
                .or_else(|| self.singbox.clone().map(|p| (RealEngineKind::SingBox, p))),
        }
    }

    pub fn summary(&self) -> Option<String> {
        match (&self.xray, &self.singbox) {
            (Some(_), Some(_)) => Some("xray + sing-box".to_string()),
            (Some(_), None) => Some("xray".to_string()),
            (None, Some(_)) => Some("sing-box".to_string()),
            (None, None) => None,
        }
    }
}

fn find_binary(work_dir: &Path, override_path: Option<&str>, names: &[&str]) -> Option<PathBuf> {
    if let Some(ov) = override_path.filter(|s| !s.trim().is_empty()) {
        let p = PathBuf::from(ov.trim());
        if p.exists() {
            return Some(p);
        }
        if let Ok(found) = which::which(ov.trim()) {
            return Some(found);
        }
    }

    for name in names {
        let local_bin = work_dir.join("bin").join(name);
        if local_bin.exists() {
            return Some(local_bin);
        }
        let local_root = work_dir.join(name);
        if local_root.exists() {
            return Some(local_root);
        }
    }

    for name in names {
        if let Ok(found) = which::which(name) {
            return Some(found);
        }
    }

    None
}

#[derive(Debug, Clone)]
pub struct RealCheckResult {
    pub node: ProxyNode,
    pub ok: bool,
    pub latency_ms: Option<u64>,
    pub engine: Option<String>,
    pub error: Option<String>,
}

struct TempFileGuard(PathBuf);

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn allocate_free_port() -> std::io::Result<u16> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    drop(listener);
    Ok(port)
}

pub async fn check_node_real(
    node: &ProxyNode,
    engines: &DetectedEngines,
    timeout_ms: u64,
) -> RealCheckResult {
    let Some((kind, bin_path)) = engines.select_for(node) else {
        return RealCheckResult {
            node: node.clone(),
            ok: false,
            latency_ms: None,
            engine: None,
            error: Some(format!(
                "Нет подходящего движка (xray/sing-box) для протокола {}",
                node.protocol
            )),
        };
    };

    let port = match allocate_free_port() {
        Ok(p) => p,
        Err(e) => {
            return RealCheckResult {
                node: node.clone(),
                ok: false,
                latency_ms: None,
                engine: Some(kind.as_str().to_string()),
                error: Some(format!("Не удалось выделить локальный порт: {}", e)),
            };
        }
    };

    let config_json = match kind {
        RealEngineKind::Xray => build_xray_config(node, port),
        RealEngineKind::SingBox => build_singbox_config(node, port),
    };

    let config_json = match config_json {
        Some(cfg) => cfg,
        None => {
            return RealCheckResult {
                node: node.clone(),
                ok: false,
                latency_ms: None,
                engine: Some(kind.as_str().to_string()),
                error: Some("Конфиг узла не поддерживается генератором".to_string()),
            };
        }
    };

    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let cfg_path = std::env::temp_dir().join(format!(
        "inxy_check_{}_{}_{}.json",
        std::process::id(),
        kind.as_str(),
        seq
    ));

    if let Err(e) = std::fs::write(&cfg_path, config_json.to_string()) {
        return RealCheckResult {
            node: node.clone(),
            ok: false,
            latency_ms: None,
            engine: Some(kind.as_str().to_string()),
            error: Some(format!("Ошибка записи временного конфига: {}", e)),
        };
    }
    let _guard = TempFileGuard(cfg_path.clone());

    let mut cmd = Command::new(&bin_path);
    cmd.arg("run")
        .arg("-c")
        .arg(&cfg_path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);

    #[cfg(windows)]
    {
        // CREATE_NO_WINDOW prevents flashing console popups on Windows Desktop
        cmd.creation_flags(0x0800_0000);
    }

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            return RealCheckResult {
                node: node.clone(),
                ok: false,
                latency_ms: None,
                engine: Some(kind.as_str().to_string()),
                error: Some(format!("Ошибка запуска {}: {}", kind.as_str(), e)),
            };
        }
    };

    // Wait for local HTTP proxy port to start listening
    let ready_deadline = Instant::now() + Duration::from_millis(1800);
    let mut proxy_ready = false;
    while Instant::now() < ready_deadline {
        if let Ok(Some(status)) = child.try_wait() {
            return RealCheckResult {
                node: node.clone(),
                ok: false,
                latency_ms: None,
                engine: Some(kind.as_str().to_string()),
                error: Some(format!("{} завершился при старте ({})", kind.as_str(), status)),
            };
        }
        if TcpStream::connect(("127.0.0.1", port)).await.is_ok() {
            proxy_ready = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(45)).await;
    }

    if !proxy_ready {
        let _ = child.kill().await;
        let _ = child.wait().await;
        return RealCheckResult {
            node: node.clone(),
            ok: false,
            latency_ms: None,
            engine: Some(kind.as_str().to_string()),
            error: Some(format!("{} не открыл локальный порт {}", kind.as_str(), port)),
        };
    }

    let proxy_url = format!("http://127.0.0.1:{}", port);
    let client_res = reqwest::Client::builder()
        .proxy(match reqwest::Proxy::all(&proxy_url) {
            Ok(p) => p,
            Err(e) => {
                let _ = child.kill().await;
                let _ = child.wait().await;
                return RealCheckResult {
                    node: node.clone(),
                    ok: false,
                    latency_ms: None,
                    engine: Some(kind.as_str().to_string()),
                    error: Some(format!("Proxy URL error: {}", e)),
                };
            }
        })
        .timeout(Duration::from_millis(timeout_ms))
        .connect_timeout(Duration::from_millis(timeout_ms))
        .redirect(reqwest::redirect::Policy::none())
        .build();

    let client = match client_res {
        Ok(c) => c,
        Err(e) => {
            let _ = child.kill().await;
            let _ = child.wait().await;
            return RealCheckResult {
                node: node.clone(),
                ok: false,
                latency_ms: None,
                engine: Some(kind.as_str().to_string()),
                error: Some(format!("HTTP client build error: {}", e)),
            };
        }
    };

    // Request 1 (cold): verifies end-to-end HTTPS tunnel through proxy and warms up keep-alive TLS session
    let cold_started = Instant::now();
    let probe1 = client.get(TEST_URL).send().await;

    let result = match probe1 {
        Ok(resp) => {
            let code = resp.status().as_u16();
            // Drain response body so reqwest returns the TLS tunnel to the keep-alive pool
            let _ = resp.bytes().await;
            let cold_ms = cold_started.elapsed().as_millis().max(1) as u64;

            if code == 204 || (200..300).contains(&code) {
                // Request 2 (warm keep-alive): measures true 1-RTT latency through the already-open tunnel
                // (without double-counting cold TCP + Reality + TLS handshakes)
                let warm_started = Instant::now();
                let warm_timeout = Duration::from_millis(timeout_ms.min(3000));
                let measured_ms = match tokio::time::timeout(
                    warm_timeout,
                    client.get(TEST_URL).send(),
                )
                .await
                {
                    Ok(Ok(resp2)) => {
                        let code2 = resp2.status().as_u16();
                        let _ = resp2.bytes().await;
                        if code2 == 204 || (200..300).contains(&code2) {
                            let warm_ms = warm_started.elapsed().as_millis().max(1) as u64;
                            warm_ms.min(cold_ms)
                        } else {
                            cold_ms
                        }
                    }
                    _ => cold_ms,
                };

                RealCheckResult {
                    node: node.clone(),
                    ok: true,
                    latency_ms: Some(measured_ms),
                    engine: Some(kind.as_str().to_string()),
                    error: None,
                }
            } else {
                RealCheckResult {
                    node: node.clone(),
                    ok: false,
                    latency_ms: None,
                    engine: Some(kind.as_str().to_string()),
                    error: Some(format!("generate_204 вернул HTTP {}", code)),
                }
            }
        }
        Err(e) => RealCheckResult {
            node: node.clone(),
            ok: false,
            latency_ms: None,
            engine: Some(kind.as_str().to_string()),
            error: Some(format!("Нет реального трафика: {:#}", anyhow::Error::from(e))),
        },
    };

    let _ = child.kill().await;
    let _ = child.wait().await;
    result
}

pub async fn run_stage2_real_checks(
    nodes: Vec<ProxyNode>,
    engines: &DetectedEngines,
    concurrency: usize,
    timeout_ms: u64,
    sink: &SharedSink,
    cancel: &Arc<AtomicBool>,
) -> Vec<RealCheckResult> {
    let total = nodes.len();
    if total == 0 {
        return Vec::new();
    }

    let concurrency = concurrency.clamp(1, 32);
    let sem = Arc::new(Semaphore::new(concurrency));
    let done_counter = Arc::new(AtomicUsize::new(0));
    let alive_counter = Arc::new(AtomicUsize::new(0));
    let engines = Arc::new(engines.clone());

    sink.progress(
        "stage2",
        0,
        total,
        format!(
            "Этап 2 (реальный трафик {}): проверка {} узлов ({} потоков)...",
            engines.summary().unwrap_or_else(|| "none".to_string()),
            total,
            concurrency
        ),
        false,
    );

    let results: Vec<RealCheckResult> = stream::iter(nodes)
        .map(|node| {
            let sem = sem.clone();
            let engines = engines.clone();
            let sink = sink.clone();
            let done_counter = done_counter.clone();
            let alive_counter = alive_counter.clone();
            let cancel = cancel.clone();

            async move {
                if cancel.load(Ordering::Relaxed) {
                    return RealCheckResult {
                        node,
                        ok: false,
                        latency_ms: None,
                        engine: None,
                        error: Some("Cancelled".to_string()),
                    };
                }

                let _permit = sem.acquire_owned().await.expect("semaphore open");
                if cancel.load(Ordering::Relaxed) {
                    return RealCheckResult {
                        node,
                        ok: false,
                        latency_ms: None,
                        engine: None,
                        error: Some("Cancelled".to_string()),
                    };
                }

                let res = check_node_real(&node, &engines, timeout_ms).await;
                let done_now = done_counter.fetch_add(1, Ordering::Relaxed) + 1;
                if res.ok {
                    alive_counter.fetch_add(1, Ordering::Relaxed);
                    sink.log(
                        LogLevel::Success,
                        "stage2",
                        format!(
                            "OK {}:{} ({}, {}мс, sni:{})",
                            res.node.host,
                            res.node.port,
                            res.engine.as_deref().unwrap_or("core"),
                            res.latency_ms.unwrap_or(0),
                            res.node.effective_sni().unwrap_or("-")
                        ),
                    );
                } else {
                    sink.log(
                        LogLevel::Dropped,
                        "stage2",
                        format!(
                            "Провал {}:{} ({}) — {}",
                            res.node.host,
                            res.node.port,
                            res.node.protocol,
                            res.error.as_deref().unwrap_or("failed")
                        ),
                    );
                }

                sink.progress(
                    "stage2",
                    done_now,
                    total,
                    format!(
                        "Реальный трафик: {}/{} проверено, рабочих: {}",
                        done_now,
                        total,
                        alive_counter.load(Ordering::Relaxed)
                    ),
                    false,
                );
                res
            }
        })
        .buffer_unordered(concurrency)
        .collect()
        .await;

    sink.log(
        LogLevel::Success,
        "stage2",
        format!(
            "Этап 2 завершён: {}/{} узлов пропустили реальный HTTPS-трафик",
            alive_counter.load(Ordering::Relaxed),
            total
        ),
    );

    results
}

pub fn build_xray_config(node: &ProxyNode, local_http_port: u16) -> Option<Value> {
    let outbound = match &node.params {
        NodeParams::Vless {
            uuid,
            encryption,
            flow,
            pbk,
            sid,
            spx,
            fp,
            path,
            service_name,
            alpn,
            allow_insecure,
            header_type,
            mode,
        } => {
            let mut user = json!({
                "id": uuid,
                "encryption": if encryption.is_empty() { "none" } else { encryption.as_str() }
            });
            if let Some(f) = flow.as_deref().filter(|s| !s.is_empty()) {
                user["flow"] = json!(f);
            }

            let stream = build_xray_stream_settings(
                node,
                pbk.as_deref(),
                sid.as_deref(),
                spx.as_deref(),
                fp.as_deref(),
                path.as_deref(),
                service_name.as_deref(),
                alpn,
                *allow_insecure,
                header_type.as_deref(),
                mode.as_deref(),
            );

            json!({
                "tag": "proxy",
                "protocol": "vless",
                "settings": {
                    "vnext": [{
                        "address": node.host,
                        "port": node.port,
                        "users": [user]
                    }]
                },
                "streamSettings": stream
            })
        }
        NodeParams::Vmess {
            uuid,
            alter_id,
            cipher,
            path,
            fp,
            alpn,
            allow_insecure,
            header_type,
        } => {
            let stream = build_xray_stream_settings(
                node,
                None,
                None,
                None,
                fp.as_deref(),
                path.as_deref(),
                None,
                alpn,
                *allow_insecure,
                header_type.as_deref(),
                None,
            );
            json!({
                "tag": "proxy",
                "protocol": "vmess",
                "settings": {
                    "vnext": [{
                        "address": node.host,
                        "port": node.port,
                        "users": [{
                            "id": uuid,
                            "alterId": alter_id,
                            "security": cipher
                        }]
                    }]
                },
                "streamSettings": stream
            })
        }
        NodeParams::Trojan {
            password,
            fp,
            path,
            service_name,
            alpn,
            allow_insecure,
        } => {
            let stream = build_xray_stream_settings(
                node,
                None,
                None,
                None,
                fp.as_deref(),
                path.as_deref(),
                service_name.as_deref(),
                alpn,
                *allow_insecure,
                None,
                None,
            );
            json!({
                "tag": "proxy",
                "protocol": "trojan",
                "settings": {
                    "servers": [{
                        "address": node.host,
                        "port": node.port,
                        "password": password
                    }]
                },
                "streamSettings": stream
            })
        }
        NodeParams::Shadowsocks {
            method, password, ..
        } => {
            json!({
                "tag": "proxy",
                "protocol": "shadowsocks",
                "settings": {
                    "servers": [{
                        "address": node.host,
                        "port": node.port,
                        "method": method,
                        "password": password
                    }]
                }
            })
        }
        NodeParams::Hysteria2 { .. } => return None,
    };

    Some(json!({
        "log": { "loglevel": "none" },
        "inbounds": [{
            "tag": "http-in",
            "listen": "127.0.0.1",
            "port": local_http_port,
            "protocol": "http",
            "settings": {}
        }],
        "outbounds": [outbound]
    }))
}

#[allow(clippy::too_many_arguments)]
fn build_xray_stream_settings(
    node: &ProxyNode,
    pbk: Option<&str>,
    sid: Option<&str>,
    spx: Option<&str>,
    fp: Option<&str>,
    path: Option<&str>,
    service_name: Option<&str>,
    alpn: &[String],
    allow_insecure: bool,
    header_type: Option<&str>,
    mode: Option<&str>,
) -> Value {
    let network = match node.transport.as_deref().unwrap_or("tcp") {
        "raw" => "tcp",
        other => other,
    };
    let security = node.security.as_deref().unwrap_or("none");
    let mut stream = Map::new();
    stream.insert("network".to_string(), json!(network));
    stream.insert("security".to_string(), json!(security));

    let sni = node
        .effective_sni()
        .unwrap_or(node.host.as_str())
        .to_string();

    if security == "reality" {
        stream.insert(
            "realitySettings".to_string(),
            json!({
                "serverName": sni,
                "fingerprint": fp.filter(|s| !s.is_empty()).unwrap_or("chrome"),
                "publicKey": pbk.unwrap_or(""),
                "shortId": sid.unwrap_or(""),
                "spiderX": spx.unwrap_or("/")
            }),
        );
    } else if security == "tls" || security == "xtls" {
        let mut tls = Map::new();
        tls.insert("serverName".to_string(), json!(sni));
        tls.insert("allowInsecure".to_string(), json!(allow_insecure));
        if let Some(fingerprint) = fp.filter(|s| !s.is_empty()) {
            tls.insert("fingerprint".to_string(), json!(fingerprint));
        }
        if !alpn.is_empty() {
            tls.insert("alpn".to_string(), json!(alpn));
        }
        stream.insert("tlsSettings".to_string(), Value::Object(tls));
    }

    match network {
        "ws" => {
            let mut ws = Map::new();
            ws.insert("path".to_string(), json!(path.unwrap_or("/")));
            if let Some(h) = node.ws_host.as_deref().or(node.sni.as_deref()) {
                ws.insert("headers".to_string(), json!({ "Host": h }));
            }
            stream.insert("wsSettings".to_string(), Value::Object(ws));
        }
        "grpc" => {
            let mut grpc = Map::new();
            grpc.insert(
                "serviceName".to_string(),
                json!(service_name.or(path).unwrap_or("")),
            );
            if let Some(m) = mode.filter(|s| !s.is_empty()) {
                grpc.insert("multiMode".to_string(), json!(m == "multi"));
            }
            stream.insert("grpcSettings".to_string(), Value::Object(grpc));
        }
        "xhttp" | "splithttp" => {
            let mut xhttp = Map::new();
            xhttp.insert("path".to_string(), json!(path.unwrap_or("/")));
            if let Some(h) = node.ws_host.as_deref().or(node.sni.as_deref()) {
                xhttp.insert("host".to_string(), json!(h));
            }
            if let Some(m) = mode.filter(|s| !s.is_empty()) {
                xhttp.insert("mode".to_string(), json!(m));
            }
            let key = if network == "splithttp" {
                "splithttpSettings"
            } else {
                "xhttpSettings"
            };
            stream.insert(key.to_string(), Value::Object(xhttp));
        }
        "httpupgrade" => {
            let mut hu = Map::new();
            hu.insert("path".to_string(), json!(path.unwrap_or("/")));
            if let Some(h) = node.ws_host.as_deref().or(node.sni.as_deref()) {
                hu.insert("host".to_string(), json!(h));
            }
            stream.insert("httpupgradeSettings".to_string(), Value::Object(hu));
        }
        "h2" | "http" => {
            let mut h2 = Map::new();
            h2.insert("path".to_string(), json!(path.unwrap_or("/")));
            if let Some(h) = node.ws_host.as_deref().or(node.sni.as_deref()) {
                h2.insert("host".to_string(), json!([h]));
            }
            stream.insert("httpSettings".to_string(), Value::Object(h2));
        }
        "tcp" => {
            if let Some("http") = header_type {
                let mut req = Map::new();
                req.insert("path".to_string(), json!([path.unwrap_or("/")]));
                if let Some(h) = node.ws_host.as_deref() {
                    req.insert("headers".to_string(), json!({ "Host": [h] }));
                }
                stream.insert(
                    "tcpSettings".to_string(),
                    json!({
                        "header": {
                            "type": "http",
                            "request": Value::Object(req)
                        }
                    }),
                );
            }
        }
        _ => {}
    }

    Value::Object(stream)
}

pub fn build_singbox_config(node: &ProxyNode, local_http_port: u16) -> Option<Value> {
    let sni = node
        .effective_sni()
        .unwrap_or(node.host.as_str())
        .to_string();

    let outbound = match &node.params {
        NodeParams::Vless {
            uuid,
            flow,
            pbk,
            sid,
            fp,
            path,
            service_name,
            alpn,
            allow_insecure,
            ..
        } => {
            let mut obj = Map::new();
            obj.insert("type".to_string(), json!("vless"));
            obj.insert("tag".to_string(), json!("proxy"));
            obj.insert("server".to_string(), json!(node.host));
            obj.insert("server_port".to_string(), json!(node.port));
            obj.insert("uuid".to_string(), json!(uuid));
            if let Some(f) = flow.as_deref().filter(|s| !s.is_empty()) {
                obj.insert("flow".to_string(), json!(f));
            }
            if let Some(tls) = build_singbox_tls(
                node.security.as_deref(),
                &sni,
                fp.as_deref(),
                pbk.as_deref(),
                sid.as_deref(),
                alpn,
                *allow_insecure,
            ) {
                obj.insert("tls".to_string(), tls);
            }
            if let Some(tr) = build_singbox_transport(
                node.transport.as_deref(),
                node.ws_host.as_deref().or(node.sni.as_deref()),
                path.as_deref(),
                service_name.as_deref(),
            ) {
                obj.insert("transport".to_string(), tr);
            }
            Value::Object(obj)
        }
        NodeParams::Vmess {
            uuid,
            alter_id,
            cipher,
            path,
            fp,
            alpn,
            allow_insecure,
            ..
        } => {
            let mut obj = Map::new();
            obj.insert("type".to_string(), json!("vmess"));
            obj.insert("tag".to_string(), json!("proxy"));
            obj.insert("server".to_string(), json!(node.host));
            obj.insert("server_port".to_string(), json!(node.port));
            obj.insert("uuid".to_string(), json!(uuid));
            obj.insert("alter_id".to_string(), json!(alter_id));
            obj.insert("security".to_string(), json!(cipher));
            if let Some(tls) = build_singbox_tls(
                node.security.as_deref(),
                &sni,
                fp.as_deref(),
                None,
                None,
                alpn,
                *allow_insecure,
            ) {
                obj.insert("tls".to_string(), tls);
            }
            if let Some(tr) = build_singbox_transport(
                node.transport.as_deref(),
                node.ws_host.as_deref().or(node.sni.as_deref()),
                path.as_deref(),
                None,
            ) {
                obj.insert("transport".to_string(), tr);
            }
            Value::Object(obj)
        }
        NodeParams::Trojan {
            password,
            fp,
            path,
            service_name,
            alpn,
            allow_insecure,
        } => {
            let mut obj = Map::new();
            obj.insert("type".to_string(), json!("trojan"));
            obj.insert("tag".to_string(), json!("proxy"));
            obj.insert("server".to_string(), json!(node.host));
            obj.insert("server_port".to_string(), json!(node.port));
            obj.insert("password".to_string(), json!(password));
            if let Some(tls) = build_singbox_tls(
                Some("tls"),
                &sni,
                fp.as_deref(),
                None,
                None,
                alpn,
                *allow_insecure,
            ) {
                obj.insert("tls".to_string(), tls);
            }
            if let Some(tr) = build_singbox_transport(
                node.transport.as_deref(),
                node.ws_host.as_deref().or(node.sni.as_deref()),
                path.as_deref(),
                service_name.as_deref(),
            ) {
                obj.insert("transport".to_string(), tr);
            }
            Value::Object(obj)
        }
        NodeParams::Shadowsocks {
            method, password, ..
        } => json!({
            "type": "shadowsocks",
            "tag": "proxy",
            "server": node.host,
            "server_port": node.port,
            "method": method,
            "password": password
        }),
        NodeParams::Hysteria2 {
            password,
            obfs,
            obfs_password,
            allow_insecure,
            ..
        } => {
            let mut obj = Map::new();
            obj.insert("type".to_string(), json!("hysteria2"));
            obj.insert("tag".to_string(), json!("proxy"));
            obj.insert("server".to_string(), json!(node.host));
            obj.insert("server_port".to_string(), json!(node.port));
            obj.insert("password".to_string(), json!(password));
            if let Some(obfs_type) = obfs.as_deref().filter(|s| !s.is_empty()) {
                obj.insert(
                    "obfs".to_string(),
                    json!({
                        "type": obfs_type,
                        "password": obfs_password.as_deref().unwrap_or("")
                    }),
                );
            }
            obj.insert(
                "tls".to_string(),
                json!({
                    "enabled": true,
                    "server_name": sni,
                    "insecure": allow_insecure
                }),
            );
            Value::Object(obj)
        }
    };

    Some(json!({
        "log": { "level": "fatal" },
        "inbounds": [{
            "type": "http",
            "tag": "http-in",
            "listen": "127.0.0.1",
            "listen_port": local_http_port
        }],
        "outbounds": [outbound]
    }))
}

fn build_singbox_tls(
    security: Option<&str>,
    sni: &str,
    fp: Option<&str>,
    pbk: Option<&str>,
    sid: Option<&str>,
    alpn: &[String],
    allow_insecure: bool,
) -> Option<Value> {
    let sec = security.unwrap_or("none");
    if sec != "tls" && sec != "reality" && sec != "xtls" {
        return None;
    }

    let mut tls = Map::new();
    tls.insert("enabled".to_string(), json!(true));
    tls.insert("server_name".to_string(), json!(sni));
    tls.insert("insecure".to_string(), json!(allow_insecure));

    if !alpn.is_empty() {
        tls.insert("alpn".to_string(), json!(alpn));
    }

    if let Some(fingerprint) = fp.filter(|s| !s.is_empty()) {
        tls.insert(
            "utls".to_string(),
            json!({
                "enabled": true,
                "fingerprint": fingerprint
            }),
        );
    } else if sec == "reality" {
        tls.insert(
            "utls".to_string(),
            json!({
                "enabled": true,
                "fingerprint": "chrome"
            }),
        );
    }

    if sec == "reality" {
        tls.insert(
            "reality".to_string(),
            json!({
                "enabled": true,
                "public_key": pbk.unwrap_or(""),
                "short_id": sid.unwrap_or("")
            }),
        );
    }

    Some(Value::Object(tls))
}

fn build_singbox_transport(
    transport: Option<&str>,
    host: Option<&str>,
    path: Option<&str>,
    service_name: Option<&str>,
) -> Option<Value> {
    match transport.unwrap_or("tcp") {
        "ws" => {
            let mut tr = Map::new();
            tr.insert("type".to_string(), json!("ws"));
            tr.insert("path".to_string(), json!(path.unwrap_or("/")));
            if let Some(h) = host {
                tr.insert("headers".to_string(), json!({ "Host": h }));
            }
            Some(Value::Object(tr))
        }
        "grpc" => Some(json!({
            "type": "grpc",
            "service_name": service_name.or(path).unwrap_or("")
        })),
        "httpupgrade" => {
            let mut tr = Map::new();
            tr.insert("type".to_string(), json!("httpupgrade"));
            tr.insert("path".to_string(), json!(path.unwrap_or("/")));
            if let Some(h) = host {
                tr.insert("host".to_string(), json!(h));
            }
            Some(Value::Object(tr))
        }
        "h2" | "http" => {
            let mut tr = Map::new();
            tr.insert("type".to_string(), json!("http"));
            tr.insert("path".to_string(), json!(path.unwrap_or("/")));
            if let Some(h) = host {
                tr.insert("host".to_string(), json!([h]));
            }
            Some(Value::Object(tr))
        }
        _ => None,
    }
}
