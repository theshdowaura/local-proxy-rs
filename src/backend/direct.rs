use anyhow::{Context, Result};
use async_trait::async_trait;
use std::sync::Arc;
use tokio::net::UdpSocket;
use tokio::sync::mpsc;
use tracing::warn;

use crate::backend::{BackendHandle, UdpForward};
use crate::config::Config;

pub async fn build(cfg: &Config) -> Result<BackendHandle> {
    let socket = Arc::new(
        UdpSocket::bind("0.0.0.0:0")
            .await
            .context("bind direct udp")?,
    );
    socket
        .connect(cfg.upstream_udp)
        .await
        .with_context(|| format!("connect direct udp {}", cfg.upstream_udp))?;

    let (tx, rx) = mpsc::channel(128);
    let recv_socket = socket.clone();
    tokio::spawn(async move {
        let mut buf = vec![0u8; 65535];
        loop {
            match recv_socket.recv(&mut buf).await {
                Ok(sz) => {
                    if tx.send(buf[..sz].to_vec()).await.is_err() {
                        break;
                    }
                }
                Err(err) => {
                    warn!("direct udp recv failed: {err:?}");
                    break;
                }
            }
        }
    });

    Ok(BackendHandle {
        forward: Arc::new(DirectForward { socket }),
        inbound: rx,
        remote_label: cfg.upstream_udp.to_string(),
    })
}

struct DirectForward {
    socket: Arc<UdpSocket>,
}

#[async_trait]
impl UdpForward for DirectForward {
    async fn send(&self, payload: &[u8]) -> Result<()> {
        self.socket
            .send(payload)
            .await
            .context("send direct udp payload")?;
        Ok(())
    }
}
