mod backend;
mod config;
mod frame;
mod tcp_proxy;
mod udp_mux;

use anyhow::Result;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> Result<()> {
    let cfg = config::Config::parse()?;
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new(cfg.log_level.clone())),
        )
        .try_init()
        .ok();

    let backend = backend::build(&cfg).await?;
    let udp_mux = udp_mux::UdpMuxHandle::spawn(
        cfg.listen_udp,
        backend.forward,
        backend.inbound,
        backend.remote_label,
    )
    .await?;

    tcp_proxy::run(cfg, udp_mux).await
}
