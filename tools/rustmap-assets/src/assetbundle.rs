//! The AssetBundle object (class 142) — the only place the original asset *paths* survive.
//!
//! Textures in Rust's bundles are named after the shader slot they fill (`_MainTex0`,
//! `_BumpMap0`), which says nothing about what they depict. The AssetBundle's container
//! maps every asset's project path — `assets/content/nature/.../grass_a.png` — to its
//! path id, so the path is what identifies a texture, not its name.

use std::io::{self, Read, Seek, SeekFrom};

pub struct Entry {
    pub path: String,
    pub path_id: i64,
}

struct R<'a, T: Read + Seek>(&'a mut T, u64);

impl<T: Read + Seek> R<'_, T> {
    fn i32(&mut self) -> io::Result<i32> {
        let mut b = [0u8; 4];
        self.0.read_exact(&mut b)?;
        Ok(i32::from_le_bytes(b))
    }
    fn i64(&mut self) -> io::Result<i64> {
        let mut b = [0u8; 8];
        self.0.read_exact(&mut b)?;
        Ok(i64::from_le_bytes(b))
    }
    fn string(&mut self) -> io::Result<String> {
        let len = self.i32()?;
        if !(0..=4096).contains(&len) {
            return Err(bad("implausible string length"));
        }
        let mut b = vec![0u8; len as usize];
        self.0.read_exact(&mut b)?;
        self.align()?;
        Ok(String::from_utf8_lossy(&b).into_owned())
    }
    fn align(&mut self) -> io::Result<()> {
        let pos = self.0.stream_position()? - self.1;
        let pad = (4 - (pos % 4)) % 4;
        if pad > 0 {
            self.0.seek(SeekFrom::Current(pad as i64))?;
        }
        Ok(())
    }
}

fn bad(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.to_string())
}

/// `base` is the start of the serialized file — Unity aligns strings relative to it.
pub fn read<T: Read + Seek>(file: &mut T, start: u64, base: u64) -> io::Result<Vec<Entry>> {
    file.seek(SeekFrom::Start(start))?;
    let mut r = R(file, base);

    let _name = r.string()?;
    let preload_count = r.i32()?;
    if !(0..=50_000_000).contains(&preload_count) {
        return Err(bad("implausible preload table size"));
    }
    // m_PreloadTable: PPtr { fileID i32, pathID i64 }, unaligned and packed.
    r.0.seek(SeekFrom::Current(preload_count as i64 * 12))?;

    let count = r.i32()?;
    if !(0..=1_000_000).contains(&count) {
        return Err(bad("implausible container size"));
    }

    let mut out = Vec::with_capacity(count as usize);
    for _ in 0..count {
        let path = r.string()?;
        let _preload_index = r.i32()?;
        let _preload_size = r.i32()?;
        let _file_id = r.i32()?;
        let path_id = r.i64()?;
        // A container key is always a lowercase project path; anything else means the
        // layout drifted and every later entry would be garbage read as if it were real.
        if !path.starts_with("assets/") {
            return Err(bad("container entry is not an asset path"));
        }
        out.push(Entry { path, path_id });
    }
    Ok(out)
}
