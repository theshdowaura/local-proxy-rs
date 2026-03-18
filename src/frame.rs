use anyhow::{Context, Result, anyhow};
use std::io::ErrorKind;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

pub const HEADER_SIZE: usize = 6;

#[derive(Debug, Clone)]
pub struct Frame {
    pub cmd: u16,
    pub raw: Vec<u8>,
}

impl Frame {
    pub async fn read_from<R>(reader: &mut R) -> Result<Option<Self>>
    where
        R: AsyncRead + Unpin,
    {
        let mut header = [0u8; HEADER_SIZE];
        match reader.read_exact(&mut header).await {
            Ok(_) => {}
            Err(err) if err.kind() == ErrorKind::UnexpectedEof => return Ok(None),
            Err(err) => return Err(err).context("read frame header"),
        }

        let declared = u16::from_le_bytes([header[0], header[1]]) as usize;
        if declared < 2 {
            return Err(anyhow!("invalid frame length: {declared}"));
        }
        let body_len = declared - 2;
        let mut raw = Vec::with_capacity(HEADER_SIZE + body_len);
        raw.extend_from_slice(&header);
        raw.resize(HEADER_SIZE + body_len, 0);
        reader
            .read_exact(&mut raw[HEADER_SIZE..])
            .await
            .context("read frame body")?;
        let cmd = u16::from_le_bytes([raw[4], raw[5]]);
        Ok(Some(Self { cmd, raw }))
    }

    pub async fn write_to<W>(&self, writer: &mut W) -> Result<()>
    where
        W: AsyncWrite + Unpin,
    {
        writer
            .write_all(&self.raw)
            .await
            .context("write frame bytes")?;
        Ok(())
    }

    pub fn rewrite_udp_addr(&mut self, udp_addr_wire: [u8; 6]) -> bool {
        if self.cmd != 0x09FB || self.raw.len() < 16 {
            return false;
        }
        self.raw[10..16].copy_from_slice(&udp_addr_wire);
        true
    }

    pub fn udp_session_uid(&self) -> Option<u32> {
        if self.cmd != 0x09FB || self.raw.len() < 10 {
            return None;
        }
        Some(u32::from_le_bytes([
            self.raw[6],
            self.raw[7],
            self.raw[8],
            self.raw[9],
        ]))
    }
}
