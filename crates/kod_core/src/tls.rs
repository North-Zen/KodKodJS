//! TLS networking implementation for `node:tls` and `https` in KodKodJS

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, RootCertStore, ServerConfig, SignatureScheme};
use std::collections::HashMap;
use std::io::BufReader;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, Once};
use tokio::io::AsyncReadExt;
use tokio::net::TcpStream;
use tokio_rustls::{TlsAcceptor, TlsConnector};

static CRYPTO_INIT: Once = Once::new();

pub fn ensure_crypto_provider() {
    CRYPTO_INIT.call_once(|| {
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
}

#[derive(Debug)]
struct NoCertificateVerification;

impl ServerCertVerifier for NoCertificateVerification {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &rustls::crypto::ring::default_provider().signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &rustls::crypto::ring::default_provider().signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        rustls::crypto::ring::default_provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}

pub fn build_client_config(reject_unauthorized: bool) -> Arc<ClientConfig> {
    build_client_config_alpn(reject_unauthorized, Vec::new())
}

pub fn build_client_config_alpn(
    reject_unauthorized: bool,
    alpn_protocols: Vec<Vec<u8>>,
) -> Arc<ClientConfig> {
    build_client_config_with_ca(reject_unauthorized, None, alpn_protocols)
        .expect("default TLS root store configuration should never fail")
}

pub fn build_client_config_with_ca(
    reject_unauthorized: bool,
    ca_pem: Option<&str>,
    alpn_protocols: Vec<Vec<u8>>,
) -> Result<Arc<ClientConfig>, String> {
    ensure_crypto_provider();
    let mut cfg = if !reject_unauthorized {
        ClientConfig::builder()
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(NoCertificateVerification))
            .with_no_client_auth()
    } else if let Some(pem) = ca_pem.filter(|s| !s.trim().is_empty()) {
        let certs: Vec<CertificateDer<'static>> =
            rustls_pemfile::certs(&mut BufReader::new(pem.as_bytes()))
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| format!("Failed to parse CA certificate PEM: {}", e))?;
        if certs.is_empty() {
            return Err("No certificates found in CA PEM".to_string());
        }
        let mut root_store = RootCertStore::empty();
        let (added, _ignored) = root_store.add_parsable_certificates(certs);
        if added == 0 {
            return Err("No valid CA certificates found in CA PEM".to_string());
        }
        ClientConfig::builder()
            .with_root_certificates(root_store)
            .with_no_client_auth()
    } else {
        let mut root_store = RootCertStore::empty();
        root_store.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        ClientConfig::builder()
            .with_root_certificates(root_store)
            .with_no_client_auth()
    };
    if !alpn_protocols.is_empty() {
        cfg.alpn_protocols = alpn_protocols;
    }
    Ok(Arc::new(cfg))
}

pub fn build_server_config(cert_pem: &str, key_pem: &str) -> Result<Arc<ServerConfig>, String> {
    build_server_config_alpn(cert_pem, key_pem, Vec::new())
}

pub fn build_server_config_alpn(
    cert_pem: &str,
    key_pem: &str,
    alpn_protocols: Vec<Vec<u8>>,
) -> Result<Arc<ServerConfig>, String> {
    ensure_crypto_provider();
    let certs: Vec<CertificateDer<'static>> =
        rustls_pemfile::certs(&mut BufReader::new(cert_pem.as_bytes()))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("Failed to parse certificate PEM: {}", e))?;
    if certs.is_empty() {
        return Err("No certificates found in cert PEM".to_string());
    }

    let key: PrivateKeyDer<'static> =
        rustls_pemfile::private_key(&mut BufReader::new(key_pem.as_bytes()))
            .map_err(|e| format!("Failed to parse private key PEM: {}", e))?
            .ok_or_else(|| "No private key found in key PEM".to_string())?;

    let mut cfg = ServerConfig::builder()
        .with_no_client_auth()
        .with_single_cert(certs, key)
        .map_err(|e| format!("Failed to build TLS ServerConfig: {}", e))?;
    if !alpn_protocols.is_empty() {
        cfg.alpn_protocols = alpn_protocols;
    }

    Ok(Arc::new(cfg))
}

pub fn parse_server_name(host: &str) -> Result<ServerName<'static>, String> {
    ServerName::try_from(host.to_string())
        .map_err(|e| format!("Invalid TLS server name '{}': {}", host, e))
}

#[derive(serde::Serialize, Clone, Debug)]
#[serde(tag = "type")]
pub enum TlsEvent {
    #[serde(rename = "secureConnection")]
    SecureConnection {
        server_id: u64,
        socket_id: u64,
        remote_addr: String,
        remote_port: u16,
    },
    #[serde(rename = "secureConnect")]
    SecureConnect { socket_id: u64 },
    #[serde(rename = "data")]
    Data { socket_id: u64, data_hex: String },
    #[serde(rename = "drain")]
    Drain { socket_id: u64 },
    #[serde(rename = "end")]
    End { socket_id: u64 },
    #[serde(rename = "close")]
    Close { socket_id: u64 },
    #[serde(rename = "error")]
    Error { socket_id: u64, error: String },
}

#[derive(serde::Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct TlsConnectOptions {
    #[serde(default = "default_true")]
    reject_unauthorized: bool,
    servername: Option<String>,
    ca: Option<String>,
}

fn default_true() -> bool {
    true
}

static NEXT_TLS_SOCKET_ID: AtomicU64 = AtomicU64::new(1);
static NEXT_TLS_SERVER_ID: AtomicU64 = AtomicU64::new(1);
static ACTIVE_TLS_SERVERS: crate::runtime_state::ScopedCounter =
    crate::runtime_state::ScopedCounter::new();
static ACTIVE_TLS_SOCKETS: crate::runtime_state::ScopedCounter =
    crate::runtime_state::ScopedCounter::new();

static TLS_EVENTS_QUEUE: crate::runtime_state::ScopedEventQueue<TlsEvent> =
    crate::runtime_state::ScopedEventQueue::new();
static TLS_SOCKET_WRITERS: LazyLock<Mutex<HashMap<u64, crate::net::SocketWriter>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static TLS_SERVER_SHUTDOWNS: LazyLock<Mutex<HashMap<u64, tokio::sync::broadcast::Sender<()>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static TLS_SERVER_OWNERS: LazyLock<Mutex<HashMap<u64, crate::runtime_state::RuntimeId>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn push_event(runtime_id: crate::runtime_state::RuntimeId, event: TlsEvent) {
    TLS_EVENTS_QUEUE.push(runtime_id, event);
}

pub fn poll_tls_events() -> String {
    TLS_EVENTS_QUEUE.drain_json(crate::runtime_state::current_runtime_id())
}

pub fn has_active_tls_work() -> bool {
    let runtime_id = crate::runtime_state::current_runtime_id();
    ACTIVE_TLS_SERVERS.get(runtime_id) > 0 || ACTIVE_TLS_SOCKETS.get(runtime_id) > 0
}

pub(crate) fn cleanup_runtime(runtime_id: crate::runtime_state::RuntimeId) {
    TLS_EVENTS_QUEUE.remove_runtime(runtime_id);
    ACTIVE_TLS_SERVERS.clear(runtime_id);
    ACTIVE_TLS_SOCKETS.clear(runtime_id);
    let owned: Vec<u64> = TLS_SERVER_OWNERS
        .lock()
        .unwrap()
        .iter()
        .filter_map(|(&id, &owner)| (owner == runtime_id).then_some(id))
        .collect();
    for server_id in owned {
        close_tls_server(server_id);
    }
}

pub fn start_tls_server(
    port: u16,
    host: &str,
    cert_pem: &str,
    key_pem: &str,
) -> Result<u64, String> {
    let server_config = build_server_config(cert_pem, key_pem)?;
    let acceptor = TlsAcceptor::from(server_config);

    let runtime_id = crate::runtime_state::current_runtime_id();
    let server_id = NEXT_TLS_SERVER_ID.fetch_add(1, Ordering::SeqCst);
    let bound =
        crate::net_common::prepare_tcp_server(port, host, server_id, &TLS_SERVER_SHUTDOWNS)?;
    TLS_SERVER_OWNERS
        .lock()
        .unwrap()
        .insert(server_id, runtime_id);
    ACTIVE_TLS_SERVERS.inc(runtime_id);

    crate::net_common::spawn_tcp_accept_loop(
        crate::http::get_runtime(),
        "TLS",
        bound,
        true,
        move |tcp_stream, peer_addr| {
            let acceptor = acceptor.clone();
            tokio::spawn(async move {
                match acceptor.accept(tcp_stream).await {
                    Ok(tls_stream) => {
                        let socket_id = NEXT_TLS_SOCKET_ID.fetch_add(1, Ordering::SeqCst);
                        ACTIVE_TLS_SOCKETS.inc(runtime_id);

                        push_event(
                            runtime_id,
                            TlsEvent::SecureConnection {
                                server_id,
                                socket_id,
                                remote_addr: peer_addr.ip().to_string(),
                                remote_port: peer_addr.port(),
                            },
                        );

                        spawn_tls_socket_handlers(runtime_id, socket_id, tls_stream);
                    }
                    Err(e) => {
                        tracing::debug!("TLS server handshake failed: {}", e);
                    }
                }
            });
        },
        || {},
    );

    Ok(server_id)
}

pub fn connect_tls_socket(host: &str, port: u16, options_json: &str) -> u64 {
    let runtime_id = crate::runtime_state::current_runtime_id();
    let opts: TlsConnectOptions = serde_json::from_str(options_json).unwrap_or_default();
    let target_host = if host.is_empty() || host == "localhost" {
        "127.0.0.1".to_string()
    } else {
        host.to_string()
    };
    let sni_host = opts
        .servername
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            if host.is_empty() {
                "127.0.0.1".to_string()
            } else {
                host.to_string()
            }
        });
    let addr = format!("{}:{}", target_host, port);
    let reject_unauthorized = opts.reject_unauthorized;
    let ca_pem = opts.ca;

    let socket_id = NEXT_TLS_SOCKET_ID.fetch_add(1, Ordering::SeqCst);
    ACTIVE_TLS_SOCKETS.inc(runtime_id);

    let rt = crate::http::get_runtime();
    rt.spawn(async move {
        let client_config =
            match build_client_config_with_ca(reject_unauthorized, ca_pem.as_deref(), Vec::new()) {
                Ok(cfg) => cfg,
                Err(e) => {
                    push_event(
                        runtime_id,
                        TlsEvent::Error {
                            socket_id,
                            error: e,
                        },
                    );
                    push_event(runtime_id, TlsEvent::Close { socket_id });
                    ACTIVE_TLS_SOCKETS.dec(runtime_id);
                    return;
                }
            };
        let connector = TlsConnector::from(client_config);

        let server_name = match parse_server_name(&sni_host) {
            Ok(name) => name,
            Err(e) => {
                push_event(
                    runtime_id,
                    TlsEvent::Error {
                        socket_id,
                        error: e,
                    },
                );
                push_event(runtime_id, TlsEvent::Close { socket_id });
                ACTIVE_TLS_SOCKETS.dec(runtime_id);
                return;
            }
        };

        match TcpStream::connect(&addr).await {
            Ok(tcp_stream) => match connector.connect(server_name, tcp_stream).await {
                Ok(tls_stream) => {
                    push_event(runtime_id, TlsEvent::SecureConnect { socket_id });
                    spawn_tls_socket_handlers(runtime_id, socket_id, tls_stream);
                }
                Err(e) => {
                    push_event(
                        runtime_id,
                        TlsEvent::Error {
                            socket_id,
                            error: format!("TLS handshake error: {}", e),
                        },
                    );
                    push_event(runtime_id, TlsEvent::Close { socket_id });
                    ACTIVE_TLS_SOCKETS.dec(runtime_id);
                }
            },
            Err(e) => {
                push_event(
                    runtime_id,
                    TlsEvent::Error {
                        socket_id,
                        error: e.to_string(),
                    },
                );
                push_event(runtime_id, TlsEvent::Close { socket_id });
                ACTIVE_TLS_SOCKETS.dec(runtime_id);
            }
        }
    });

    socket_id
}

fn spawn_tls_socket_handlers<S>(
    runtime_id: crate::runtime_state::RuntimeId,
    socket_id: u64,
    stream: S,
) where
    S: AsyncReadExt + tokio::io::AsyncWriteExt + Unpin + Send + 'static,
{
    let (mut read_half, write_half) = tokio::io::split(stream);
    let writer = crate::net::spawn_socket_writer(write_half, move || {
        push_event(runtime_id, TlsEvent::Drain { socket_id });
    });

    TLS_SOCKET_WRITERS.lock().unwrap().insert(socket_id, writer);

    crate::http::get_runtime().spawn(async move {
        let mut buf = [0u8; 8192];
        loop {
            match read_half.read(&mut buf).await {
                Ok(0) => {
                    push_event(runtime_id, TlsEvent::End { socket_id });
                    break;
                }
                Ok(n) => {
                    let hex = crate::zlib::bytes_to_hex(&buf[..n]);
                    push_event(
                        runtime_id,
                        TlsEvent::Data {
                            socket_id,
                            data_hex: hex,
                        },
                    );
                }
                Err(e) => {
                    push_event(
                        runtime_id,
                        TlsEvent::Error {
                            socket_id,
                            error: e.to_string(),
                        },
                    );
                    break;
                }
            }
        }

        TLS_SOCKET_WRITERS.lock().unwrap().remove(&socket_id);
        ACTIVE_TLS_SOCKETS.dec(runtime_id);
        push_event(runtime_id, TlsEvent::Close { socket_id });
    });
}

pub fn write_tls_socket(socket_id: u64, bytes: Vec<u8>) -> bool {
    let writer = TLS_SOCKET_WRITERS.lock().unwrap().get(&socket_id).cloned();
    if let Some(writer) = writer {
        writer.send_data(bytes)
    } else {
        false
    }
}

pub fn close_tls_socket(socket_id: u64) {
    let writer = TLS_SOCKET_WRITERS.lock().unwrap().get(&socket_id).cloned();
    if let Some(writer) = writer {
        writer.close();
    }
}

pub fn close_tls_server(server_id: u64) {
    let owner = TLS_SERVER_OWNERS.lock().unwrap().remove(&server_id);
    if crate::net_common::shutdown_server(&TLS_SERVER_SHUTDOWNS, server_id) {
        if let Some(runtime_id) = owner {
            ACTIVE_TLS_SERVERS.dec(runtime_id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tls_socket_writer_queues_all_data_and_emits_drain() {
        let rt_id = crate::runtime_state::current_runtime_id();
        let rt = crate::http::get_runtime();
        let (mut reader, writer_stream) = tokio::io::duplex(4096);
        let socket_id = 9_999_001;
        let writer = crate::net::spawn_socket_writer(writer_stream, move || {
            push_event(rt_id, TlsEvent::Drain { socket_id });
        });
        TLS_SOCKET_WRITERS.lock().unwrap().insert(socket_id, writer);

        let reader_task = rt.spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            let mut total = 0usize;
            let mut buf = [0u8; 8192];
            loop {
                match reader.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => total += n,
                }
            }
            total
        });

        let mut saw_false = false;
        let chunk = vec![b't'; 256];
        let count = 300usize;
        for _ in 0..count {
            if !write_tls_socket(socket_id, chunk.clone()) {
                saw_false = true;
            }
        }
        close_tls_socket(socket_id);
        TLS_SOCKET_WRITERS.lock().unwrap().remove(&socket_id);

        let received = rt.block_on(reader_task).unwrap();
        assert_eq!(received, count * 256, "no TLS bytes may be dropped");
        assert!(
            saw_false,
            "write_tls_socket must return false on backpressure"
        );

        let mut saw_drain = false;
        for _ in 0..50 {
            let raw = poll_tls_events();
            if raw.contains("\"type\":\"drain\"") {
                saw_drain = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(saw_drain, "expected TlsEvent::Drain after backpressure");
    }

    const TEST_CERT_PEM: &str = "\
-----BEGIN CERTIFICATE-----\n\
MIIBfTCCASOgAwIBAgIUIgNX0PItobOx13Dz9N+mwa+zY+cwCgYIKoZIzj0EAwIw\n\
FDESMBAGA1UEAwwJbG9jYWxob3N0MB4XDTI2MTIwMTE3MTQxNFoXDTM2MTEyODE3\n\
MTQxNFowFDESMBAGA1UEAwwJbG9jYWxob3N0MFkwEwYHKoZIzj0CAQYIKoZIzj0D\n\
AQcDQgAEuVhGRe5/j7uH2AwfKfvWHIvbjC0E9EbDjCuSCRsZ+h/BAR2JeYHw21HT\n\
CUWwaWE0Efad7lC2LnWNdxJ0Uo/vl6NTMFEwHQYDVR0OBBYEFMkLIOdeMkxm9fZC\n\
VYkTt9m8bJfRMB8GA1UdIwQYMBaAFMkLIOdeMkxm9fZCVYkTt9m8bJfRMA8GA1Ud\n\
EwEB/wQFMAMBAf8wCgYIKoZIzj0EAwIDSAAwRQIgGkosVnNV1UQP0eOKXO05hQw/\n\
U414z1qZDtTrI7yx1tkCIQCR9l3nOEJZjy+jQYHyu9IhWESq09Azccj4r5PcMGPF\n\
VA==\n\
-----END CERTIFICATE-----\n";

    #[test]
    fn insecure_verifier_still_verifies_handshake_signatures() {
        ensure_crypto_provider();
        let certs: Vec<CertificateDer<'static>> =
            rustls_pemfile::certs(&mut BufReader::new(TEST_CERT_PEM.as_bytes()))
                .collect::<Result<Vec<_>, _>>()
                .unwrap();
        use rustls::internal::msgs::codec::Codec;
        let verifier = NoCertificateVerification;
        let forged_dss =
            DigitallySignedStruct::read_bytes(&[0x04, 0x03, 0x00, 0x04, 0xDE, 0xAD, 0xBE, 0xEF])
                .unwrap();
        assert!(
            verifier
                .verify_tls13_signature(b"handshake-transcript", &certs[0], &forged_dss)
                .is_err(),
            "forged TLS 1.3 handshake signature must be rejected even with rejectUnauthorized: false"
        );
        assert!(
            verifier
                .verify_tls12_signature(b"handshake-transcript", &certs[0], &forged_dss)
                .is_err(),
            "forged TLS 1.2 handshake signature must be rejected even with rejectUnauthorized: false"
        );
    }

    #[test]
    fn build_client_config_with_ca_loads_custom_pem_and_rejects_invalid_pem() {
        assert!(build_client_config_with_ca(true, Some(TEST_CERT_PEM), Vec::new()).is_ok());
        assert!(build_client_config_with_ca(true, Some("not a pem cert"), Vec::new()).is_err());
    }
}
