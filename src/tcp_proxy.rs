use anyhow::{Context, Result};
use tokio::io::AsyncWriteExt;
use tokio::net::{TcpListener, TcpStream};
use tracing::{info, warn};

use crate::config::Config;
use crate::frame::Frame;
use crate::udp_mux::UdpMuxHandle;

pub async fn run(cfg: Config, udp_mux: UdpMuxHandle) -> Result<()> {
    let listener = TcpListener::bind(cfg.listen_tcp)
        .await
        .with_context(|| format!("bind local tcp {}", cfg.listen_tcp))?;
    info!(
        "local tcp proxy listening on {} => {}",
        cfg.listen_tcp, cfg.upstream_tcp
    );

    loop {
        let (client, client_addr) = listener.accept().await.context("accept tcp client")?;
        let upstream = TcpStream::connect(cfg.upstream_tcp)
            .await
            .with_context(|| format!("connect upstream tcp {}", cfg.upstream_tcp))?;
        let udp_mux = udp_mux.clone();
        tokio::spawn(async move {
            if let Err(err) = proxy_one(client, upstream, udp_mux).await {
                warn!(
                    "tcp proxy session {} ended with error: {err:#}",
                    client_addr
                );
            }
        });
    }
}

async fn proxy_one(client: TcpStream, upstream: TcpStream, udp_mux: UdpMuxHandle) -> Result<()> {
    let (mut client_r, mut client_w) = client.into_split();
    let (mut upstream_r, mut upstream_w) = upstream.into_split();

    let c2s = tokio::spawn(async move {
        while let Some(frame) = Frame::read_from(&mut client_r).await? {
            frame.write_to(&mut upstream_w).await?;
        }
        upstream_w
            .shutdown()
            .await
            .context("shutdown upstream write")?;
        Ok::<(), anyhow::Error>(())
    });

    let s2c = tokio::spawn(async move {
        while let Some(mut frame) = Frame::read_from(&mut upstream_r).await? {
            if frame.rewrite_udp_addr(udp_mux.local_addr_wire()) {
                match frame.udp_session_uid() {
                    Some(uid) => info!(
                        "rewrote udp target(s) cmd=0x{:04X} uid={} -> {}",
                        frame.cmd,
                        uid,
                        udp_mux.local_addr()
                    ),
                    None => info!(
                        "rewrote udp target(s) cmd=0x{:04X} -> {}",
                        frame.cmd,
                        udp_mux.local_addr()
                    ),
                }
            }
            frame.write_to(&mut client_w).await?;
        }
        client_w.shutdown().await.context("shutdown client write")?;
        Ok::<(), anyhow::Error>(())
    });

    let _ = tokio::try_join!(c2s, s2c)?;
    Ok(())
}
