pub mod direct;
pub mod hy2;

use anyhow::Result;
use async_trait::async_trait;
use tokio::sync::mpsc;

use crate::config::Config;

pub struct BackendHandle {
    pub forward: std::sync::Arc<dyn UdpForward>,
    pub inbound: mpsc::Receiver<Vec<u8>>,
    pub remote_label: String,
}

#[async_trait]
pub trait UdpForward: Send + Sync {
    async fn send(&self, payload: &[u8]) -> Result<()>;
}

pub async fn build(cfg: &Config) -> Result<BackendHandle> {
    if cfg.hy2_enabled() {
        hy2::build(cfg).await
    } else {
        direct::build(cfg).await
    }
}
