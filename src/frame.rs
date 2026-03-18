use anyhow::{Context, Result, anyhow};
use std::io::ErrorKind;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

pub const HEADER_SIZE: usize = 6;
const UDP_ADDR_WIRE_LEN: usize = 6;
const PLAYER_INFO_LEN: usize = 1166;
const PLAYER_INFO_UDP_TRIO_OFFSET: usize = 1120;
const PLAYER_INFO_RELEASE_ADDR_OFFSET: usize = PLAYER_INFO_UDP_TRIO_OFFSET;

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
        match rewrite_spec(self.cmd) {
            RewriteSpec::SingleAddr { offset } => {
                rewrite_single_addr(&mut self.raw, offset, udp_addr_wire)
            }
            RewriteSpec::PlayerInfoList {
                first_entry_offset,
                trailer_len,
            } => rewrite_player_info_list(
                &mut self.raw,
                first_entry_offset,
                trailer_len,
                udp_addr_wire,
            ),
            RewriteSpec::Unsupported => false,
        }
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

#[derive(Clone, Copy, Debug)]
enum RewriteSpec {
    SingleAddr {
        offset: usize,
    },
    PlayerInfoList {
        first_entry_offset: usize,
        trailer_len: usize,
    },
    Unsupported,
}

fn rewrite_spec(cmd: u16) -> RewriteSpec {
    match cmd {
        0x08C7 | 0x09FB => RewriteSpec::SingleAddr { offset: 10 },
        0x064C => RewriteSpec::PlayerInfoList {
            first_entry_offset: 12,
            trailer_len: 0,
        },
        0x0A55 => RewriteSpec::PlayerInfoList {
            first_entry_offset: 10 + 165,
            trailer_len: 256,
        },
        0x06C1 => RewriteSpec::PlayerInfoList {
            first_entry_offset: 10 + 312,
            trailer_len: 2447,
        },
        0x0A4F => RewriteSpec::PlayerInfoList {
            first_entry_offset: 10 + 165,
            trailer_len: 2447,
        },
        _ => RewriteSpec::Unsupported,
    }
}

fn rewrite_single_addr(
    raw: &mut [u8],
    offset: usize,
    udp_addr_wire: [u8; UDP_ADDR_WIRE_LEN],
) -> bool {
    let end = offset + UDP_ADDR_WIRE_LEN;
    if raw.len() < end {
        return false;
    }
    raw[offset..end].copy_from_slice(&udp_addr_wire);
    true
}

fn rewrite_player_info_list(
    raw: &mut [u8],
    first_entry_offset: usize,
    trailer_len: usize,
    udp_addr_wire: [u8; UDP_ADDR_WIRE_LEN],
) -> bool {
    if raw.len() < first_entry_offset + PLAYER_INFO_LEN + trailer_len {
        return false;
    }

    let entries_len = raw.len() - first_entry_offset - trailer_len;
    if entries_len % PLAYER_INFO_LEN != 0 {
        return false;
    }
    let entry_count = entries_len / PLAYER_INFO_LEN;
    if entry_count == 0 {
        return false;
    }

    for entry_index in 0..entry_count {
        let release_start =
            first_entry_offset + entry_index * PLAYER_INFO_LEN + PLAYER_INFO_RELEASE_ADDR_OFFSET;
        let release = &mut raw[release_start..release_start + UDP_ADDR_WIRE_LEN];
        release.copy_from_slice(&udp_addr_wire);
    }

    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_frame(cmd: u16, raw_len: usize) -> Frame {
        assert!(raw_len >= HEADER_SIZE);
        let mut raw = vec![0u8; raw_len];
        let declared = u16::try_from(raw_len - 4).unwrap();
        raw[0..2].copy_from_slice(&declared.to_le_bytes());
        raw[2..4].copy_from_slice(&[0xF0, 0x03]);
        raw[4..6].copy_from_slice(&cmd.to_le_bytes());
        Frame { cmd, raw }
    }

    fn write_trio_marker(frame: &mut Frame, entry_offset: usize, marker: u8) {
        let trio_start = entry_offset + PLAYER_INFO_UDP_TRIO_OFFSET;
        frame.raw[trio_start..trio_start + UDP_ADDR_WIRE_LEN * 3].fill(marker);
    }

    fn assert_release_rewritten_only(
        frame: &Frame,
        entry_offset: usize,
        udp_addr_wire: [u8; 6],
        marker: u8,
    ) {
        let trio_start = entry_offset + PLAYER_INFO_UDP_TRIO_OFFSET;
        let trio = &frame.raw[trio_start..trio_start + UDP_ADDR_WIRE_LEN * 3];
        assert_eq!(&trio[..6], &udp_addr_wire);
        assert_eq!(&trio[6..12], &[marker; 6]);
        assert_eq!(&trio[12..18], &[marker; 6]);
    }

    #[test]
    fn rewrites_single_udp_addr_packets() {
        let udp_addr_wire = [127, 0, 0, 1, 0x69, 0x78];

        for cmd in [0x08C7, 0x09FB] {
            let mut frame = make_frame(cmd, 16);
            frame.raw[10..16].fill(0xAA);

            assert!(frame.rewrite_udp_addr(udp_addr_wire));
            assert_eq!(&frame.raw[10..16], &udp_addr_wire);
        }
    }

    #[test]
    fn rewrites_064c_player_info_udp_trio() {
        let udp_addr_wire = [10, 20, 30, 40, 50, 60];
        let first_entry_offset = 12;
        let mut frame = make_frame(0x064C, first_entry_offset + PLAYER_INFO_LEN);
        write_trio_marker(&mut frame, first_entry_offset, 0xAA);

        assert!(frame.rewrite_udp_addr(udp_addr_wire));
        assert_release_rewritten_only(&frame, first_entry_offset, udp_addr_wire, 0xAA);
    }

    #[test]
    fn rewrites_0a55_player_info_udp_trios() {
        let udp_addr_wire = [1, 2, 3, 4, 5, 6];
        let first_entry_offset = 10 + 165;
        let trailer_len = 256;
        let entry_count = 3;
        let mut frame = make_frame(
            0x0A55,
            first_entry_offset + entry_count * PLAYER_INFO_LEN + trailer_len,
        );

        for entry_index in 0..entry_count {
            write_trio_marker(
                &mut frame,
                first_entry_offset + entry_index * PLAYER_INFO_LEN,
                0xA0 + entry_index as u8,
            );
        }

        assert!(frame.rewrite_udp_addr(udp_addr_wire));
        for entry_index in 0..entry_count {
            assert_release_rewritten_only(
                &frame,
                first_entry_offset + entry_index * PLAYER_INFO_LEN,
                udp_addr_wire,
                0xA0 + entry_index as u8,
            );
        }
    }

    #[test]
    fn rewrites_mission_room_player_info_udp_trios() {
        let udp_addr_wire = [6, 5, 4, 3, 2, 1];
        let cases = [(0x06C1, 10 + 312, 2447), (0x0A4F, 10 + 165, 2447)];

        for (cmd, first_entry_offset, trailer_len) in cases {
            let entry_count = 2;
            let mut frame = make_frame(
                cmd,
                first_entry_offset + entry_count * PLAYER_INFO_LEN + trailer_len,
            );

            for entry_index in 0..entry_count {
                write_trio_marker(
                    &mut frame,
                    first_entry_offset + entry_index * PLAYER_INFO_LEN,
                    0xB0 + entry_index as u8,
                );
            }

            assert!(frame.rewrite_udp_addr(udp_addr_wire));
            for entry_index in 0..entry_count {
                assert_release_rewritten_only(
                    &frame,
                    first_entry_offset + entry_index * PLAYER_INFO_LEN,
                    udp_addr_wire,
                    0xB0 + entry_index as u8,
                );
            }
        }
    }
}
