use anyhow::{Context, Result, anyhow};
use bytes::Bytes;

use crate::addr::{TargetAddr, parse_socket_addr};
use crate::varint::{decode_varint, write_varint};

#[derive(Debug, PartialEq, Eq)]
pub struct UdpMessage<'a> {
    pub session_id: u64,
    pub packet_id: u16,
    pub frag_id: u8,
    pub frag_total: u8,
    pub target: TargetAddr,
    pub payload: &'a [u8],
}

pub fn parse_udp_message(datagram: &[u8]) -> Result<UdpMessage<'_>> {
    if datagram.len() < 8 {
        return Err(anyhow!("udp datagram too short"));
    }
    let session_id =
        u32::from_be_bytes([datagram[0], datagram[1], datagram[2], datagram[3]]) as u64;
    let packet_id = u16::from_be_bytes([datagram[4], datagram[5]]);
    let frag_id = datagram[6];
    let frag_total = datagram[7];

    let mut slice: &[u8] = &datagram[8..];
    let addr_len = decode_varint(&mut slice)?;
    if slice.len() < addr_len as usize {
        return Err(anyhow!("udp addr len out of bounds"));
    }
    let addr_bytes = &slice[..addr_len as usize];
    let payload = &slice[addr_len as usize..];
    let target = parse_socket_addr(addr_bytes).context("parse target addr")?;

    Ok(UdpMessage {
        session_id,
        packet_id,
        frag_id,
        frag_total,
        target,
        payload,
    })
}

pub fn encode_udp_message(
    session_id: u64,
    packet_id: u16,
    target: &TargetAddr,
    payload: &[u8],
) -> Result<Bytes> {
    let mut out = Vec::with_capacity(64 + payload.len());
    out.extend_from_slice(&(session_id as u32).to_be_bytes());
    out.extend_from_slice(&packet_id.to_be_bytes());
    out.push(0);
    out.push(1);

    let addr_bytes = match target {
        TargetAddr::Socket(sa) => sa.to_string().into_bytes(),
        TargetAddr::Domain(host, port) => format!("{host}:{port}").into_bytes(),
    };
    write_varint(&mut out, addr_bytes.len() as u64);
    out.extend_from_slice(&addr_bytes);
    out.extend_from_slice(payload);
    Ok(Bytes::from(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_udp_message() {
        let tgt = TargetAddr::Domain("api.hy2.io".into(), 443);
        let payload = b"hello";
        let b = encode_udp_message(1, 2, &tgt, payload).unwrap();
        let m = parse_udp_message(&b).unwrap();
        assert_eq!(m.session_id, 1);
        assert_eq!(m.packet_id, 2);
        assert_eq!(m.frag_total, 1);
        assert_eq!(m.target, tgt);
        assert_eq!(m.payload, payload);
    }
}
