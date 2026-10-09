//! Unity's vertex layout: which attribute sits at which offset in which stream, and how to
//! read one component out of the blob.
//!
//! Split from `mesh` because it is the part with no notion of a mesh in it — it decodes a
//! packed vertex buffer given its description, and the rules are Unity's rather than Rust's.

use crate::object::Value;
use std::io;

/// Unity's VertexAttribute order; only the ones worth reading are named.
pub const CHANNEL_POSITION: usize = 0;
pub const CHANNEL_NORMAL: usize = 1;
pub const CHANNEL_UV0: usize = 4;

#[derive(Clone, Copy)]
pub struct Channel {
    pub stream: usize,
    pub offset: usize,
    pub format: u8,
    pub dimension: usize,
}

impl Channel {
    pub fn size(&self) -> usize {
        format_size(self.format) * self.dimension
    }
}

pub fn format_size(format: u8) -> usize {
    match format {
        0 | 10 | 11 => 4,        // Float32, UInt32, SInt32
        1 | 4 | 5 | 8 | 9 => 2,  // Float16, UNorm16, SNorm16, UInt16, SInt16
        _ => 1,                  // UNorm8, SNorm8, UInt8, SInt8
    }
}

fn bad(msg: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.into())
}

/// The high nibble of `dimension` carries flags, not a count.
pub fn read_channels(v: &Value) -> io::Result<Vec<Channel>> {
    let list = v
        .path("m_VertexData.m_Channels")
        .and_then(Value::as_array)
        .ok_or_else(|| bad("no m_VertexData.m_Channels"))?;
    Ok(list
        .iter()
        .map(|c| {
            let int = |k: &str| c.get(k).and_then(Value::as_i64).unwrap_or(0);
            Channel {
                stream: int("stream") as usize,
                offset: int("offset") as usize,
                format: int("format") as u8,
                dimension: (int("dimension") & 0x0f) as usize,
            }
        })
        .collect())
}

/// Bytes per vertex in each stream. A zero-dimension channel is absent, not empty.
pub fn stream_strides(channels: &[Channel]) -> Vec<usize> {
    let streams = channels.iter().filter(|c| c.dimension > 0).map(|c| c.stream).max().unwrap_or(0);
    (0..=streams)
        .map(|s| {
            channels
                .iter()
                .filter(|c| c.dimension > 0 && c.stream == s)
                .map(|c| c.offset + c.size())
                .max()
                .unwrap_or(0)
        })
        .collect()
}

/// Byte offset of each stream, plus a final entry holding the total size. Streams are laid
/// out back to back and each one starts on a 16-byte boundary — but the buffer is not
/// padded after the last stream, so the total is its unrounded end.
pub fn stream_starts(strides: &[usize], count: usize) -> Vec<usize> {
    let mut out = Vec::with_capacity(strides.len() + 1);
    let mut at = 0;
    for stride in strides {
        out.push(at);
        at = (at + stride * count).div_ceil(16) * 16;
    }
    out.push(out.last().copied().unwrap_or(0) + strides.last().copied().unwrap_or(0) * count);
    out
}

pub fn read_component(data: &[u8], at: usize, format: u8) -> f32 {
    let size = format_size(format);
    if at + size > data.len() {
        return 0.0;
    }
    let b = &data[at..at + size];
    match format {
        0 => f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
        1 => half_to_f32(u16::from_le_bytes([b[0], b[1]])),
        2 => b[0] as f32 / 255.0,
        3 => (b[0] as i8 as f32 / 127.0).max(-1.0),
        4 => u16::from_le_bytes([b[0], b[1]]) as f32 / 65535.0,
        5 => (i16::from_le_bytes([b[0], b[1]]) as f32 / 32767.0).max(-1.0),
        6 => b[0] as f32,
        7 => b[0] as i8 as f32,
        8 => u16::from_le_bytes([b[0], b[1]]) as f32,
        9 => i16::from_le_bytes([b[0], b[1]]) as f32,
        10 => u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32,
        _ => i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32,
    }
}

pub fn half_to_f32(h: u16) -> f32 {
    let sign = (h as u32 & 0x8000) << 16;
    let exponent = (h >> 10) & 0x1f;
    let mantissa = h as u32 & 0x3ff;
    let bits = match exponent {
        0 if mantissa == 0 => sign,
        // Subnormal: normalise by hand, since the exponent bias cannot express it.
        0 => {
            let shift = mantissa.leading_zeros() - 21;
            sign | ((127 - 15 - shift) << 23) | ((mantissa << (shift + 1)) & 0x7f_ffff)
        }
        0x1f => sign | 0x7f80_0000 | (mantissa << 13),
        e => sign | ((e as u32 + 127 - 15) << 23) | (mantissa << 13),
    };
    f32::from_bits(bits)
}
