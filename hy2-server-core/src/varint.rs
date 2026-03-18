use anyhow::{Result, anyhow};

pub fn decode_varint(buf: &mut &[u8]) -> Result<u64> {
    if buf.is_empty() {
        return Err(anyhow!("empty varint"));
    }
    let first = buf[0];
    let tag = first >> 6;
    let value = match tag {
        0b00 => {
            let v = (first & 0x3f) as u64;
            *buf = &buf[1..];
            v
        }
        0b01 => {
            if buf.len() < 2 {
                return Err(anyhow!("short varint"));
            }
            let v = u16::from_be_bytes([first & 0x3f, buf[1]]) as u64;
            *buf = &buf[2..];
            v
        }
        0b10 => {
            if buf.len() < 4 {
                return Err(anyhow!("short varint"));
            }
            let mut arr = [0u8; 4];
            arr.copy_from_slice(&buf[..4]);
            arr[0] &= 0x3f;
            let v = u32::from_be_bytes(arr) as u64;
            *buf = &buf[4..];
            v
        }
        0b11 => {
            if buf.len() < 8 {
                return Err(anyhow!("short varint"));
            }
            let mut arr = [0u8; 8];
            arr.copy_from_slice(&buf[..8]);
            arr[0] &= 0x3f;
            let v = u64::from_be_bytes(arr);
            *buf = &buf[8..];
            v
        }
        _ => unreachable!(),
    };
    Ok(value)
}

pub fn write_varint(buf: &mut Vec<u8>, value: u64) {
    if value < 2u64.pow(6) {
        buf.push(value as u8);
    } else if value < 2u64.pow(14) {
        let v = 0b01 << 14 | value as u16;
        buf.extend_from_slice(&v.to_be_bytes());
    } else if value < 2u64.pow(30) {
        let v = 0b10 << 30 | value as u32;
        buf.extend_from_slice(&v.to_be_bytes());
    } else {
        let v = 0b11 << 62 | value;
        buf.extend_from_slice(&v.to_be_bytes());
    }
}
