use crate::events::{LogLevel, SharedSink};
use crate::models::{Protocol, ProxyNode};
use futures::stream::{self, StreamExt};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::net::{lookup_host, TcpStream};
use tokio::sync::Semaphore;
use tokio_rustls::rustls::{
    self,
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    crypto::{ring, CryptoProvider},
    pki_types::{CertificateDer, ServerName, UnixTime},
    ClientConfig, DigitallySignedStruct, Error as RustlsError, SignatureScheme,
};
use tokio_rustls::TlsConnector;

#[derive(Debug, Clone)]
pub struct Stage1Result {
    pub node: ProxyNode,
    pub ok: bool,
    pub latency_ms: Option<u64>,
    pub tls_verified: bool,
    pub error: Option<String>,
}

#[derive(Debug)]
struct SkipServerVerification(Arc<CryptoProvider>);

impl SkipServerVerification {
    #[allow(deprecated)]
    fn new() -> Arc<Self> {
        Arc::new(Self(Arc::new(ring::default_provider())))
    }
}

impl ServerCertVerifier for SkipServerVerification {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, RustlsError> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, RustlsError> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, RustlsError> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

#[allow(deprecated)]
pub fn build_tls_connector() -> TlsConnector {
    let provider = Arc::new(ring::default_provider());
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("default TLS protocol versions")
        .dangerous()
        .with_custom_certificate_verifier(SkipServerVerification::new())
        .with_no_client_auth();
    TlsConnector::from(Arc::new(config))
}

pub async fn check_node_stage1(
    node: &ProxyNode,
    connector: &TlsConnector,
    timeout_ms: u64,
) -> Stage1Result {
    let timeout = Duration::from_millis(timeout_ms);
    let started = Instant::now();

    // Hysteria2 runs over QUIC (UDP): validate DNS reachability in Stage 1
    if node.protocol == Protocol::Hysteria2 {
        let lookup = tokio::time::timeout(timeout, lookup_host((node.host.as_str(), node.port))).await;
        return match lookup {
            Ok(Ok(mut addrs)) => {
                if addrs.next().is_some() {
                    Stage1Result {
                        node: node.clone(),
                        ok: true,
                        latency_ms: Some(started.elapsed().as_millis().max(1) as u64),
                        tls_verified: false,
                        error: None,
                    }
                } else {
                    Stage1Result {
                        node: node.clone(),
                        ok: false,
                        latency_ms: None,
                        tls_verified: false,
                        error: Some("DNS returned no addresses".to_string()),
                    }
                }
            }
            Ok(Err(e)) => Stage1Result {
                node: node.clone(),
                ok: false,
                latency_ms: None,
                tls_verified: false,
                error: Some(format!("DNS error: {}", e)),
            },
            Err(_) => Stage1Result {
                node: node.clone(),
                ok: false,
                latency_ms: None,
                tls_verified: false,
                error: Some("DNS timeout".to_string()),
            },
        };
    }

    // TCP connect check
    let tcp_stream = match tokio::time::timeout(
        timeout,
        TcpStream::connect((node.host.as_str(), node.port)),
    )
    .await
    {
        Ok(Ok(stream)) => stream,
        Ok(Err(e)) => {
            return Stage1Result {
                node: node.clone(),
                ok: false,
                latency_ms: None,
                tls_verified: false,
                error: Some(format!("TCP connect error: {}", e)),
            };
        }
        Err(_) => {
            return Stage1Result {
                node: node.clone(),
                ok: false,
                latency_ms: None,
                tls_verified: false,
                error: Some("TCP connect timeout".to_string()),
            };
        }
    };

    let _ = tcp_stream.set_nodelay(true);
    let tcp_ms = started.elapsed().as_millis().max(1) as u64;

    if !node.uses_tls() {
        return Stage1Result {
            node: node.clone(),
            ok: true,
            latency_ms: Some(tcp_ms),
            tls_verified: false,
            error: None,
        };
    }

    // TLS handshake check with node SNI (or host fallback)
    let sni_target = node
        .effective_sni()
        .unwrap_or(node.host.as_str())
        .to_string();

    let server_name = match ServerName::try_from(sni_target) {
        Ok(sn) => sn,
        Err(_) => match ServerName::try_from(node.host.clone()) {
            Ok(sn) => sn,
            Err(_) => {
                // Invalid SNI syntax — fall back to TCP result
                return Stage1Result {
                    node: node.clone(),
                    ok: true,
                    latency_ms: Some(tcp_ms),
                    tls_verified: false,
                    error: None,
                };
            }
        },
    };

    let tls_timeout = if node.is_reality() {
        Duration::from_millis(timeout_ms.min(1200))
    } else {
        timeout
    };

    match tokio::time::timeout(tls_timeout, connector.connect(server_name, tcp_stream)).await {
        Ok(Ok(_tls_stream)) => Stage1Result {
            node: node.clone(),
            ok: true,
            latency_ms: Some(started.elapsed().as_millis().max(1) as u64),
            tls_verified: true,
            error: None,
        },
        Ok(Err(e)) => {
            if node.is_reality() {
                // Reality servers require uTLS + Reality auth in ClientHello; keep TCP-alive Reality nodes for Stage 2 xray check
                Stage1Result {
                    node: node.clone(),
                    ok: true,
                    latency_ms: Some(tcp_ms),
                    tls_verified: false,
                    error: None,
                }
            } else {
                Stage1Result {
                    node: node.clone(),
                    ok: false,
                    latency_ms: None,
                    tls_verified: false,
                    error: Some(format!("TLS handshake failed: {}", e)),
                }
            }
        }
        Err(_) => {
            if node.is_reality() {
                Stage1Result {
                    node: node.clone(),
                    ok: true,
                    latency_ms: Some(tcp_ms),
                    tls_verified: false,
                    error: None,
                }
            } else {
                Stage1Result {
                    node: node.clone(),
                    ok: false,
                    latency_ms: None,
                    tls_verified: false,
                    error: Some("TLS handshake timeout".to_string()),
                }
            }
        }
    }
}

pub async fn run_stage1_checks(
    nodes: Vec<ProxyNode>,
    concurrency: usize,
    timeout_ms: u64,
    sink: &SharedSink,
    cancel: &Arc<AtomicBool>,
) -> Vec<Stage1Result> {
    let total = nodes.len();
    if total == 0 {
        return Vec::new();
    }

    let concurrency = concurrency.clamp(1, 200);
    let sem = Arc::new(Semaphore::new(concurrency));
    let connector = Arc::new(build_tls_connector());
    let done_counter = Arc::new(AtomicUsize::new(0));
    let alive_counter = Arc::new(AtomicUsize::new(0));

    sink.progress(
        "stage1",
        0,
        total,
        format!("Этап 1 (TCP/TLS): проверка {} узлов ({} потоков)...", total, concurrency),
        false,
    );

    let results: Vec<Stage1Result> = stream::iter(nodes)
        .map(|node| {
            let sem = sem.clone();
            let connector = connector.clone();
            let sink = sink.clone();
            let done_counter = done_counter.clone();
            let alive_counter = alive_counter.clone();
            let cancel = cancel.clone();

            async move {
                if cancel.load(Ordering::Relaxed) {
                    return Stage1Result {
                        node,
                        ok: false,
                        latency_ms: None,
                        tls_verified: false,
                        error: Some("Cancelled".to_string()),
                    };
                }

                let _permit = sem.acquire_owned().await.expect("semaphore open");
                if cancel.load(Ordering::Relaxed) {
                    return Stage1Result {
                        node,
                        ok: false,
                        latency_ms: None,
                        tls_verified: false,
                        error: Some("Cancelled".to_string()),
                    };
                }

                let res = check_node_stage1(&node, &connector, timeout_ms).await;
                let done_now = done_counter.fetch_add(1, Ordering::Relaxed) + 1;
                if res.ok {
                    alive_counter.fetch_add(1, Ordering::Relaxed);
                } else if done_now <= 40 || done_now % 15 == 0 {
                    sink.log(
                        LogLevel::Dropped,
                        "stage1",
                        format!(
                            "Отсеян {}:{} ({}) — {}",
                            res.node.host,
                            res.node.port,
                            res.node.protocol,
                            res.error.as_deref().unwrap_or("dead")
                        ),
                    );
                }

                if done_now == total || done_now % 10 == 0 {
                    sink.progress(
                        "stage1",
                        done_now,
                        total,
                        format!(
                            "TCP/TLS: {}/{} проверено, живых: {}",
                            done_now,
                            total,
                            alive_counter.load(Ordering::Relaxed)
                        ),
                        false,
                    );
                }
                res
            }
        })
        .buffer_unordered(concurrency)
        .collect()
        .await;

    sink.log(
        LogLevel::Success,
        "stage1",
        format!(
            "Этап 1 завершён: {}/{} прошли TCP/TLS",
            alive_counter.load(Ordering::Relaxed),
            total
        ),
    );

    results
}
