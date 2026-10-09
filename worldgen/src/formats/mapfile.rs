//! The `.map` container — `GenerateTextures` hands six layers to `World.AddMap`, and
//! `WorldSerialization.Save` writes this around them.
//!
//! ```text
//! u32 version (10)
//! i64 timestamp_ms        // v10 only; v9 has no timestamp
//! LZ4Stream chunks        // to EOF, 1 MiB blocks, HighCompression
//!   ProtoBuf.WorldData    // size, maps[], prefabs[], paths[]
//! ```
//!
//! See viewer/docs/format.md for the layer geometry; this module is the writer the viewer never
//! needed, plus enough reader to round-trip it.

pub(crate) mod chunks;
pub(crate) mod lz4block;
pub(crate) mod lz4hc;
pub mod parse;
pub mod proto;

pub(crate) use proto::{MapData, PathData, PrefabData, Vector, WorldData};

use crate::runtime::par::Par;

#[cfg(test)]
mod tests;

pub(crate) const CURRENT_VERSION: u32 = 10;

#[derive(Debug, Clone)]
pub struct Map {
    pub version: u32,
    /// `DateTimeOffset.Now.ToUnixTimeMilliseconds()` at save time. Not derivable from the seed, so
    /// a byte-exact rebuild has to be told the original value.
    pub timestamp_ms: i64,
    pub world: WorldData,
}

/// The header and the decompressed protobuf payload, before it is parsed.
pub fn payload(bytes: &[u8]) -> Result<(u32, i64, Vec<u8>), String> {
    let version = u32::from_le_bytes(bytes.get(0..4).ok_or("truncated header")?.try_into().unwrap());
    let (timestamp_ms, body) = match version {
        9 => (0, &bytes[4..]),
        10 => (
            i64::from_le_bytes(bytes.get(4..12).ok_or("truncated timestamp")?.try_into().unwrap()),
            &bytes[12..],
        ),
        other => return Err(format!("unsupported version {other}")),
    };
    Ok((version, timestamp_ms, chunks::decompress(body)?))
}

pub fn read(bytes: &[u8]) -> Result<Map, String> {
    let (version, timestamp_ms, payload) = payload(bytes)?;
    Ok(Map { version, timestamp_ms, world: parse::world(&payload)? })
}

/// The bytes are the same for any `par`; it only spreads the block compression over the pool.
pub fn write(map: &Map, par: Par) -> Vec<u8> {
    let payload = proto::serialize(&map.world);
    let mut out = Vec::with_capacity(payload.len() / 2 + 16);
    out.extend_from_slice(&map.version.to_le_bytes());
    if map.version >= 10 {
        out.extend_from_slice(&map.timestamp_ms.to_le_bytes());
    }
    out.extend_from_slice(&chunks::compress(&payload, par));
    out
}
