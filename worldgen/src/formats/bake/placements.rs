//! The `TerrainPlacement` texture bake — what `Monument` and `Mountain` read when they paint a
//! prefab's terrain patch into the world.
//!
//! A `terrainPlacement` rule names its maps by asset guid (`Texture2DRef.guid`). The guid is not a
//! capture gap: `GameManifest.GUIDToPath` resolves it against `Assets/manifest.asset`, which ships
//! in `content.bundle`, and the pixels are inline `Rgba32` in `monuments.bundle`. See
//! docs/status/CAPTURE-GAPS.md §6b for the chain and the evidence.
//!
//! This module is the **consumer** half. It reads a baked artefact and reproduces `TextureData`'s
//! accessors exactly. The **producer** is deliberately not a dependency of this crate — see
//! docs/guides/PLACEMENT-BAKE.md for why the reader cannot be a cargo path dependency here, and for the
//! artefact's byte layout.
//!
//! ## What is stored, and what is thrown away
//!
//! `TextureData` is `tex.GetPixels32()` and five accessors over it, so the bake stores the decoded
//! result of the accessor each map is actually read through, not the image:
//!
//! - height -> `i16` per texel. `BitUtility.DecodeShort` builds the short from **r (low) and b
//!   (high)**; g and a are not read, so they are not kept.
//! - topology -> the four bytes, read back as a little-endian `i32` by `DecodeInt`.
//! - splat0/splat1/biome -> the four bytes, read as `DecodeVector` (each `* 0.003921569f`).
//! - alpha and blend -> **one** byte per texel. Both are only ever read as `.w`
//!   (`Monument.ApplyAlpha`, and the blend weight in `Monument.ApplyHeight`). If a future subclass
//!   reads another channel the artefact has to be rebuilt, which is why the kind is recorded.
//! - water -> absent. `ApplyWater` is empty in both subclasses.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use crate::formats::mapfile::lz4block;

mod map;
pub use map::Map;

pub(crate) const MAGIC: &[u8; 8] = b"MAPXPLM1";
/// guid 16 + w 4 + h 4 + kind 1 + flags 1 + pad 2 + offset 8 + stored 4 + packed 4 + checksum 8.
pub(crate) const INDEX_ENTRY: usize = 52;
/// Bit 0 of `flags`: the source texture was block-compressed, so these texels came through a BC7,
/// DXT1 or DXT5 decode rather than straight out of the file. Bit-exactness for such an entry
/// additionally depends on the decoder agreeing with Unity's.
pub(crate) const FLAG_BLOCK_DECODED: u8 = 1;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Short,
    Int,
    Vector,
    Alpha,
}

impl Kind {
    fn from_byte(value: u8) -> Option<Kind> {
        Some(match value {
            0 => Kind::Short,
            1 => Kind::Int,
            2 => Kind::Vector,
            3 => Kind::Alpha,
            _ => return None,
        })
    }

    /// Bytes stored per texel.
    pub(crate) fn stride(self) -> usize {
        match self {
            Kind::Short => 2,
            Kind::Int | Kind::Vector => 4,
            Kind::Alpha => 1,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub guid: String,
    pub width: i32,
    pub height: i32,
    pub kind: Kind,
    pub block_decoded: bool,
    /// FNV-1a 64 of the uncompressed stored bytes — the artefact's own self-check.
    pub(crate) checksum: u64,
    offset: u64,
    stored_len: u32,
    packed_len: u32,
}

pub struct Bake {
    path: PathBuf,
    body: u64,
    pub entries: Vec<Entry>,
    by_guid: BTreeMap<String, usize>,
}

impl Bake {
    pub fn open(path: &Path) -> Result<Bake, String> {
        let bad = |message: String| format!("{}: {message}", path.display());
        let mut file = File::open(path).map_err(|e| bad(format!("{e}")))?;
        let mut head = [0u8; 12];
        file.read_exact(&mut head).map_err(|e| bad(format!("{e}")))?;
        if &head[..8] != MAGIC {
            return Err(bad("not a placement bake".to_string()));
        }
        let count = u32::from_le_bytes([head[8], head[9], head[10], head[11]]) as usize;
        let mut index = vec![0u8; count * INDEX_ENTRY];
        file.read_exact(&mut index).map_err(|e| bad(format!("{e}")))?;

        let mut entries = Vec::with_capacity(count);
        for record in index.as_chunks::<INDEX_ENTRY>().0 {
            let at = |i: usize| u32::from_le_bytes(record[i..i + 4].try_into().unwrap());
            let at64 = |i: usize| u64::from_le_bytes(record[i..i + 8].try_into().unwrap());
            let kind = Kind::from_byte(record[24]).ok_or_else(|| bad("bad kind byte".into()))?;
            entries.push(Entry {
                guid: record[..16].iter().map(|b| format!("{b:02x}")).collect(),
                width: at(16) as i32,
                height: at(20) as i32,
                kind,
                block_decoded: record[25] & FLAG_BLOCK_DECODED != 0,
                offset: at64(28),
                stored_len: at(36),
                packed_len: at(40),
                checksum: at64(44),
            });
        }
        let by_guid =
            entries.iter().enumerate().map(|(i, e)| (e.guid.clone(), i)).collect::<BTreeMap<_, _>>();
        Ok(Bake {
            path: path.to_path_buf(),
            body: 12 + (count * INDEX_ENTRY) as u64,
            entries,
            by_guid,
        })
    }

    pub fn entry(&self, guid: &str) -> Option<&Entry> {
        self.by_guid.get(guid).map(|i| &self.entries[*i])
    }

    /// Decompresses one map. The caller holds it: a stage paints many texels from one map, and the
    /// biggest here is 2049x2049.
    pub fn load(&self, guid: &str) -> Result<Map, String> {
        let entry = self.entry(guid).ok_or_else(|| format!("{guid} is not in the bake"))?;
        let mut file = File::open(&self.path).map_err(|e| format!("{}: {e}", self.path.display()))?;
        file.seek(SeekFrom::Start(self.body + entry.offset))
            .map_err(|e| format!("{}: {e}", self.path.display()))?;
        let mut packed = vec![0u8; entry.packed_len as usize];
        file.read_exact(&mut packed).map_err(|e| format!("{}: {e}", self.path.display()))?;
        let mut data = vec![0u8; entry.stored_len as usize];
        let written = lz4block::decompress_into(&packed, &mut data)?;
        if written != data.len() {
            return Err(format!("{guid}: unpacked {written} bytes, index says {}", data.len()));
        }
        if fnv1a(&data) != entry.checksum {
            return Err(format!("{guid}: checksum mismatch"));
        }
        Ok(Map::new(entry.width, entry.height, entry.kind, data))
    }
}


/// Where a bake built from these bundles belongs.
///
/// Same shape as [`crate::stages::erosion_splat`]'s erosion cache: a derived file under the temp
/// directory, keyed so a stale one cannot be mistaken for a fresh one. The bake is deterministic
/// given the bundles, and the bundles change only on a game update, so each one's path, length and
/// modification time is a sufficient key — and far cheaper than hashing 4 GB. The producer writes
/// this path and the port reads it, which is the whole of the contract between them.
pub fn cache_path(bundles: &[&Path]) -> Result<PathBuf, String> {
    let mut hash = 0xcbf29ce484222325u64;
    let mut mix = |word: u64| {
        hash ^= word;
        hash = hash.wrapping_mul(0x100000001b3);
    };
    for bundle in bundles {
        for byte in bundle.to_string_lossy().to_lowercase().bytes() {
            mix(byte as u64);
        }
        let meta = std::fs::metadata(bundle).map_err(|e| format!("{}: {e}", bundle.display()))?;
        mix(meta.len());
        let stamp = meta
            .modified()
            .map_err(|e| format!("{}: {e}", bundle.display()))?
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|e| format!("{}: {e}", bundle.display()))?;
        mix(stamp.as_secs());
    }
    Ok(std::env::temp_dir().join(format!("mapx-placements-{hash:016x}.bin")))
}

pub fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf29ce484222325u64;
    for byte in bytes {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

#[cfg(test)]
mod tests;
