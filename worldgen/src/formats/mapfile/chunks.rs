//! lz4net's `LZ4Stream` container: a bare sequence of chunks with no magic number and no trailer.
//! Per chunk: varint flags, varint originalLength, varint compressedLength (only when the
//! Compressed bit is set), then that many bytes of a raw LZ4 block.

use super::{lz4block, lz4hc};
use crate::runtime::par::Par;

/// `LZ4Stream`'s default, and what `WorldSerialization.Save` uses.
pub(crate) const BLOCK_SIZE: usize = 1 << 20;

const COMPRESSED: u64 = 1;
const HIGH_COMPRESSION: u64 = 2;

fn write_varint(out: &mut Vec<u8>, mut value: u64) {
    loop {
        let byte = (value & 0x7F) as u8;
        value >>= 7;
        out.push(byte | if value != 0 { 0x80 } else { 0 });
        if value == 0 {
            return;
        }
    }
}

fn read_varint(src: &[u8], at: &mut usize) -> Result<u64, String> {
    let (mut value, mut shift) = (0u64, 0u32);
    loop {
        let byte = *src.get(*at).ok_or("truncated varint")?;
        *at += 1;
        value |= ((byte & 0x7F) as u64) << shift;
        if byte & 0x80 == 0 {
            return Ok(value);
        }
        shift += 7;
        if shift >= 64 {
            return Err("varint too long".into());
        }
    }
}

/// Compresses with `HighCompression`, matching `new LZ4Stream(.., LZ4StreamFlags.HighCompression)`.
/// A chunk that does not shrink is stored raw and loses the Compressed bit — but keeps the
/// HighCompression bit, which is why flags 2 appears in real files alongside flags 3.
///
/// Each block is encoded from a fresh dictionary, so blocks compress concurrently and the stream is
/// their concatenation in order.
pub(crate) fn compress(payload: &[u8], par: Par) -> Vec<u8> {
    let blocks: Vec<&[u8]> = payload.chunks(BLOCK_SIZE).collect();
    let mut chunks: Vec<Vec<u8>> = vec![Vec::new(); blocks.len()];
    par.map1(&mut chunks, 1, |start, part| {
        for (k, chunk) in part.iter_mut().enumerate() {
            *chunk = compress_block(blocks[start + k]);
        }
    });
    chunks.concat()
}

fn compress_block(block: &[u8]) -> Vec<u8> {
    // Slack past dst_len: the encoder's own bounds checks are transcribed from the C#, which
    // writes into a buffer it then abandons. See lz4hc.
    let mut encoded = vec![0u8; block.len() + 64];
    let n = lz4hc::compress_hc32(block, &mut encoded, block.len() as i32);

    let (body, flags): (&[u8], u64) = if n <= 0 || n as usize >= block.len() {
        (block, HIGH_COMPRESSION)
    } else {
        (&encoded[..n as usize], HIGH_COMPRESSION | COMPRESSED)
    };

    let mut out = Vec::with_capacity(body.len() + 16);
    write_varint(&mut out, flags);
    write_varint(&mut out, block.len() as u64);
    if flags & COMPRESSED != 0 {
        write_varint(&mut out, body.len() as u64);
    }
    out.extend_from_slice(body);
    out
}

pub(crate) fn decompress(src: &[u8]) -> Result<Vec<u8>, String> {
    let mut at = 0usize;
    let mut out = Vec::new();
    while at < src.len() {
        let flags = read_varint(src, &mut at)?;
        if flags >> 2 != 0 {
            return Err(format!("unsupported chunk flags {flags}"));
        }
        let original = read_varint(src, &mut at)? as usize;
        let stored =
            if flags & COMPRESSED != 0 { read_varint(src, &mut at)? as usize } else { original };
        let body = src.get(at..at + stored).ok_or("truncated chunk")?;
        at += stored;

        if flags & COMPRESSED != 0 {
            let start = out.len();
            out.resize(start + original, 0);
            let n = lz4block::decompress_into(body, &mut out[start..])?;
            out.truncate(start + n);
        } else {
            out.extend_from_slice(body);
        }
    }
    Ok(out)
}
