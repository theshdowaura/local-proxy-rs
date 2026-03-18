use anyhow::{Context, Result, anyhow};
use async_trait::async_trait;
use h3::client;
use http::Request;
use hy2_server_core::addr::TargetAddr;
use hy2_server_core::proto::{encode_udp_message, parse_udp_message};
use quinn::{
    ClientConfig, Connection, Endpoint, TransportConfig, crypto::rustls::QuicClientConfig,
};
use rustls::DigitallySignedStruct;
use rustls::Error as RustlsError;
use rustls::SignatureScheme;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::sync::Arc;
use std::sync::atomic::{AtomicU16, Ordering};
use tokio::sync::mpsc;
use tracing::{info, warn};

use crate::backend::{BackendHandle, UdpForward};
use crate::config::Config;

pub async fn build(cfg: &Config) -> Result<BackendHandle> {
    let hy2_host = cfg
        .hy2_host
        .clone()
        .ok_or_else(|| anyhow!("hy2 backend requires host"))?;
    let hy2_password = cfg
        .hy2_password
        .clone()
        .ok_or_else(|| anyhow!("hy2 backend requires password"))?;
    let target_socket = cfg.hy2_target_udp.unwrap_or(cfg.upstream_udp);
    let target = TargetAddr::Socket(target_socket);

    let tls = build_tls_config(cfg)?;
    let quic = Arc::new(QuicClientConfig::try_from(tls).context("build quic tls config")?);
    let mut client_config = ClientConfig::new(quic);
    let mut transport = TransportConfig::default();
    transport.datagram_receive_buffer_size(Some(1024 * 1024));
    transport.enable_segmentation_offload(false);
    client_config.transport_config(Arc::new(transport));

    let mut endpoint =
        Endpoint::client(SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0)))
            .context("create quinn endpoint")?;
    endpoint.set_default_client_config(client_config);

    let remote = resolve_remote(&hy2_host, cfg.hy2_port)
        .await
        .with_context(|| format!("resolve hy2 endpoint {}:{}", hy2_host, cfg.hy2_port))?;
    let connecting = endpoint
        .connect(remote, cfg.hy2_server_name())
        .context("start hy2 connect")?;
    let conn = connecting.await.context("await hy2 connect")?;
    info!("hy2 connected to {}", remote);

    auth_h3(&conn, &hy2_password).await?;

    let (tx, rx) = mpsc::channel(128);
    let read_conn = conn.clone();
    tokio::spawn(async move {
        loop {
            match read_conn.read_datagram().await {
                Ok(datagram) => match parse_udp_message(&datagram) {
                    Ok(msg) => {
                        if tx.send(msg.payload.to_vec()).await.is_err() {
                            break;
                        }
                    }
                    Err(err) => warn!("hy2 datagram decode failed: {err:#}"),
                },
                Err(err) => {
                    warn!("hy2 datagram read failed: {err}");
                    break;
                }
            }
        }
    });

    Ok(BackendHandle {
        forward: Arc::new(Hy2Forward {
            conn,
            target,
            session_id: 1,
            next_packet_id: AtomicU16::new(0),
        }),
        inbound: rx,
        remote_label: format!("hy2://{}:{} => {}", hy2_host, cfg.hy2_port, target_socket),
    })
}

struct Hy2Forward {
    conn: Connection,
    target: TargetAddr,
    session_id: u64,
    next_packet_id: AtomicU16,
}

#[async_trait]
impl UdpForward for Hy2Forward {
    async fn send(&self, payload: &[u8]) -> Result<()> {
        let packet_id = self.next_packet_id.fetch_add(1, Ordering::Relaxed);
        let datagram = encode_udp_message(self.session_id, packet_id, &self.target, payload)
            .context("encode hy2 udp datagram")?;
        self.conn
            .send_datagram_wait(datagram)
            .await
            .context("send hy2 udp datagram")?;
        Ok(())
    }
}

async fn auth_h3(conn: &Connection, password: &str) -> Result<()> {
    let h3_conn = h3_quinn::Connection::new(conn.clone());
    let (mut driver, mut send_request) = client::new(h3_conn).await.context("start h3 client")?;

    let request = Request::builder()
        .method("POST")
        .uri("https://hysteria/auth")
        .header("host", "hysteria")
        .header("hysteria-auth", password)
        .body(())
        .context("build h3 auth request")?;

    let mut stream = send_request
        .send_request(request)
        .await
        .context("send h3 auth request")?;
    stream.finish().await.context("finish h3 auth stream")?;
    let response = stream
        .recv_response()
        .await
        .context("recv h3 auth response")?;
    if response.status().as_u16() != 233 {
        return Err(anyhow!(
            "hy2 auth rejected with status {}",
            response.status()
        ));
    }
    tokio::spawn(async move {
        let _keepalive = send_request;
        let err = std::future::poll_fn(|cx| driver.poll_close(cx)).await;
        warn!("h3 driver ended: {err}");
    });
    Ok(())
}

async fn resolve_remote(host: &str, port: u16) -> Result<SocketAddr> {
    let mut addrs = tokio::net::lookup_host((host, port))
        .await
        .context("lookup hy2 host")?;
    addrs
        .next()
        .ok_or_else(|| anyhow!("no socket address resolved for hy2 host"))
}

fn build_tls_config(cfg: &Config) -> Result<rustls::ClientConfig> {
    if !cfg.hy2_insecure {
        return Err(anyhow!(
            "secure hy2 certificate verification is not wired yet; use --hy2-insecure true for MVP"
        ));
    }

    let mut tls = rustls::ClientConfig::builder_with_provider(
        rustls::crypto::ring::default_provider().into(),
    )
    .with_safe_default_protocol_versions()
    .context("tls protocol versions")?
    .dangerous()
    .with_custom_certificate_verifier(Arc::new(NoCertificateVerification))
    .with_no_client_auth();
    tls.alpn_protocols = vec![cfg.hy2_alpn.as_bytes().to_vec(), b"hy2".to_vec()];
    Ok(tls)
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
    ) -> std::result::Result<ServerCertVerified, RustlsError> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, RustlsError> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, RustlsError> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![
            SignatureScheme::ECDSA_NISTP256_SHA256,
            SignatureScheme::ECDSA_NISTP384_SHA384,
            SignatureScheme::ED25519,
            SignatureScheme::RSA_PSS_SHA256,
            SignatureScheme::RSA_PSS_SHA384,
            SignatureScheme::RSA_PSS_SHA512,
            SignatureScheme::RSA_PKCS1_SHA256,
            SignatureScheme::RSA_PKCS1_SHA384,
            SignatureScheme::RSA_PKCS1_SHA512,
        ]
    }
}
