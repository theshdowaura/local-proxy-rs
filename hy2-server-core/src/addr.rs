use anyhow::{Result, anyhow};
use std::net::SocketAddr;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TargetAddr {
    Socket(SocketAddr),
    Domain(String, u16),
}

pub fn parse_socket_addr(input: &[u8]) -> Result<TargetAddr> {
    if let Ok(s) = std::str::from_utf8(input) {
        if let Ok(sa) = s.parse() {
            return Ok(TargetAddr::Socket(sa));
        }
        if let Some((host, port_str)) = s.rsplit_once(':')
            && !host.is_empty()
            && let Ok(port) = port_str.parse::<u16>()
        {
            return Ok(TargetAddr::Domain(host.to_string(), port));
        }
    }

    if !input.is_empty() {
        match input[0] {
            0x01 if input.len() == 1 + 4 + 2 => {
                let ip = std::net::Ipv4Addr::new(input[1], input[2], input[3], input[4]);
                let port = u16::from_be_bytes([input[5], input[6]]);
                return Ok(TargetAddr::Socket(SocketAddr::new(ip.into(), port)));
            }
            0x04 if input.len() == 1 + 16 + 2 => {
                let mut buf = [0u8; 16];
                buf.copy_from_slice(&input[1..17]);
                let ip = std::net::Ipv6Addr::from(buf);
                let port = u16::from_be_bytes([input[17], input[18]]);
                return Ok(TargetAddr::Socket(SocketAddr::new(ip.into(), port)));
            }
            0x03 => {
                if input.len() < 2 {
                    return Err(anyhow!("bad domain length"));
                }
                let len = input[1] as usize;
                if input.len() != 2 + len + 2 {
                    return Err(anyhow!("domain length mismatch"));
                }
                let host = std::str::from_utf8(&input[2..2 + len])?.to_string();
                let port = u16::from_be_bytes([input[2 + len], input[3 + len]]);
                return Ok(TargetAddr::Domain(host, port));
            }
            _ => {}
        }
    }

    Err(anyhow!("invalid socket address syntax"))
}
