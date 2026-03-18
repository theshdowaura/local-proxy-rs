use anyhow::{Context, Result};
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::sync::Arc;
use tokio::net::UdpSocket;
use tokio::sync::{Mutex, mpsc};
use tracing::{debug, info, warn};

use crate::backend::UdpForward;

#[derive(Clone)]
pub struct UdpMuxHandle {
    local_addr: SocketAddr,
    local_addr_wire: [u8; 6],
}

impl UdpMuxHandle {
    pub async fn spawn(
        listen_addr: SocketAddr,
        forward: Arc<dyn UdpForward>,
        mut inbound: mpsc::Receiver<Vec<u8>>,
        remote_label: String,
    ) -> Result<Self> {
        let socket = Arc::new(
            UdpSocket::bind(listen_addr)
                .await
                .with_context(|| format!("bind local udp {}", listen_addr))?,
        );
        let local_addr = socket.local_addr().context("read local udp addr")?;
        let local_addr_wire = encode_udp_addr(local_addr)?;
        let client_addr = Arc::new(Mutex::new(None::<SocketAddr>));

        {
            let socket = socket.clone();
            let client_addr = client_addr.clone();
            let forward = forward.clone();
            tokio::spawn(async move {
                let mut buf = vec![0u8; 65535];
                loop {
                    match socket.recv_from(&mut buf).await {
                        Ok((sz, from)) => {
                            {
                                let mut guard = client_addr.lock().await;
                                if guard.as_ref() != Some(&from) {
                                    *guard = Some(from);
                                    info!("udp mux learned client addr {}", from);
                                }
                            }
                            if let Err(err) = forward.send(&buf[..sz]).await {
                                warn!("udp mux forward failed: {err:#}");
                            }
                        }
                        Err(err) => {
                            warn!("udp mux recv_from failed: {err:?}");
                            break;
                        }
                    }
                }
            });
        }

        {
            let socket = socket.clone();
            let client_addr = client_addr.clone();
            tokio::spawn(async move {
                while let Some(payload) = inbound.recv().await {
                    let peer = *client_addr.lock().await;
                    if let Some(peer) = peer {
                        if let Err(err) = socket.send_to(&payload, peer).await {
                            warn!("udp mux send_to client failed: {err:?}");
                            break;
                        }
                    } else {
                        debug!("udp mux dropped {} bytes before client bind", payload.len());
                    }
                }
            });
        }

        info!("udp mux listening on {} for {}", local_addr, remote_label);
        Ok(Self {
            local_addr,
            local_addr_wire,
        })
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    pub fn local_addr_wire(&self) -> [u8; 6] {
        self.local_addr_wire
    }
}

fn encode_udp_addr(addr: SocketAddr) -> Result<[u8; 6]> {
    let ipv4 = match addr {
        SocketAddr::V4(v4) => *v4.ip(),
        SocketAddr::V6(_) => {
            return Err(anyhow::anyhow!(
                "local proxy MVP only supports IPv4 udp rewrite"
            ));
        }
    };
    let sockaddr = SocketAddrV4::new(
        if ipv4.is_unspecified() {
            Ipv4Addr::LOCALHOST
        } else {
            ipv4
        },
        addr.port(),
    );
    let mut out = [0u8; 6];
    out[..4].copy_from_slice(&sockaddr.ip().octets());
    out[4..].copy_from_slice(&sockaddr.port().to_be_bytes());
    Ok(out)
}
