//! Minimal reader for Unity's `UnityFS` asset bundles — enough to get at the bytes
//! inside, not a general Unity asset library.
//!
//! Rust ships its content as UnityFS bundles (Unity 6000.3.15, LZ4HC blocks). Nothing in
//! the `.map` format names a monument or describes a material, so anything beyond raw
//! terrain has to come from here.
//!
//! Pairs with `serialized.rs`, which reads the object table out of the decompressed
//! stream.


use std::io::{self, Read, Seek, SeekFrom, Write};

pub struct Header {
    pub unity_version: String,
    pub revision: String,
    pub size: i64,
    pub compressed_blocks_info: u32,
    pub uncompressed_blocks_info: u32,
    pub flags: u32,
}

impl Header {
    /// Low six bits of `flags` select the block codec; the rest are layout hints.
    pub fn compression(&self) -> u32 {
        self.flags & 0x3f
    }
}

pub struct Block {
    pub compressed: u32,
    pub uncompressed: u32,
    pub flags: u16,
}

/// One file inside the bundle, addressed in the concatenated decompressed stream. The
/// serialized file and its `.resS` companion (where large texture and mesh payloads
/// live) are separate nodes, so both are needed to read a texture at all.
pub struct Node {
    pub offset: u64,
    pub size: u64,
    pub flags: u32,
    pub name: String,
}

pub struct Bundle<R: Read + Seek> {
    reader: R,
    pub header: Header,
    pub blocks: Vec<Block>,
    pub nodes: Vec<Node>,
    /// Where block 0's bytes begin in the file. Only meaningful together with [`Bundle::stored`].
    pub data_start: u64,
}

impl<R: Read + Seek> Bundle<R> {
    /// Whether every block is stored verbatim, so the file *is* the decompressed stream from
    /// [`Bundle::data_start`] on and a node can be read with a plain seek.
    ///
    /// Worth asking because a stored bundle has one block the size of the whole file (Rust's
    /// `monuments.bundle` is 3 GB), and both `extract_to` and `slice::read_spans` materialise a
    /// block at a time — 3 GB of resident memory to read a 64 KB texture.
    pub fn stored(&self) -> bool {
        self.blocks.iter().all(|b| b.flags & 0x3f == 0 && b.compressed == b.uncompressed)
    }
}

fn read_exact<R: Read>(r: &mut R, n: usize) -> io::Result<Vec<u8>> {
    let mut v = vec![0u8; n];
    r.read_exact(&mut v)?;
    Ok(v)
}

fn u32_be(r: &mut impl Read) -> io::Result<u32> {
    let mut b = [0u8; 4];
    r.read_exact(&mut b)?;
    Ok(u32::from_be_bytes(b))
}

fn cstring(r: &mut impl Read) -> io::Result<String> {
    let mut out = Vec::new();
    let mut b = [0u8; 1];
    loop {
        r.read_exact(&mut b)?;
        if b[0] == 0 {
            break;
        }
        out.push(b[0]);
    }
    Ok(String::from_utf8_lossy(&out).into_owned())
}

impl<R: Read + Seek> Bundle<R> {
    pub fn open(mut reader: R) -> io::Result<Self> {
        let signature = cstring(&mut reader)?;
        if signature != "UnityFS" {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("not a UnityFS bundle: {signature:?}"),
            ));
        }
        let _version = u32_be(&mut reader)?;
        let unity_version = cstring(&mut reader)?;
        let revision = cstring(&mut reader)?;

        let mut b = [0u8; 8];
        reader.read_exact(&mut b)?;
        let header = Header {
            unity_version,
            revision,
            size: i64::from_be_bytes(b),
            compressed_blocks_info: u32_be(&mut reader)?,
            uncompressed_blocks_info: u32_be(&mut reader)?,
            flags: u32_be(&mut reader)?,
        };

        // 0x80 puts the directory at the end of the file; 0x200 pads it to 16 bytes.
        if header.flags & 0x80 != 0 {
            let end = header.size - header.compressed_blocks_info as i64;
            reader.seek(SeekFrom::Start(end as u64))?;
        } else if header.flags & 0x200 != 0 {
            let here = reader.stream_position()?;
            reader.seek(SeekFrom::Start((here + 15) & !15))?;
        }

        let raw = read_exact(&mut reader, header.compressed_blocks_info as usize)?;
        let info = decompress(&raw, header.uncompressed_blocks_info as usize, header.compression())?;

        // Directory: 16-byte hash, the block table, then the node table.
        let mut c = io::Cursor::new(&info[16..]);
        let count = u32_be(&mut c)?;
        let mut blocks = Vec::with_capacity(count as usize);
        for _ in 0..count {
            let uncompressed = u32_be(&mut c)?;
            let compressed = u32_be(&mut c)?;
            let mut f = [0u8; 2];
            c.read_exact(&mut f)?;
            blocks.push(Block { compressed, uncompressed, flags: u16::from_be_bytes(f) });
        }

        let node_count = u32_be(&mut c)?;
        let mut nodes = Vec::with_capacity(node_count as usize);
        for _ in 0..node_count {
            let mut b = [0u8; 8];
            c.read_exact(&mut b)?;
            let offset = u64::from_be_bytes(b);
            c.read_exact(&mut b)?;
            let size = u64::from_be_bytes(b);
            let flags = u32_be(&mut c)?;
            nodes.push(Node { offset, size, flags, name: cstring(&mut c)? });
        }

        if header.flags & 0x80 != 0 {
            // Data starts after the header, which is where we were before seeking.
            let after_header = header.size - header.compressed_blocks_info as i64
                - blocks.iter().map(|b| b.compressed as i64).sum::<i64>();
            reader.seek(SeekFrom::Start(after_header as u64))?;
        }

        let data_start = reader.stream_position()?;
        Ok(Self { reader, header, blocks, nodes, data_start })
    }

    /// Writes the concatenated decompressed stream to `path`, which the node offsets
    /// then index into. Via a file rather than memory because these bundles reach several
    /// GB decompressed, and texture extraction needs random access, not a single pass.
    pub fn extract_to(&mut self, path: &std::path::Path) -> io::Result<u64> {
        let mut out = io::BufWriter::new(std::fs::File::create(path)?);
        let mut written = 0u64;
        self.for_each_block(|_, data| {
            out.write_all(data)?;
            written += data.len() as u64;
            Ok(true)
        })?;
        out.flush()?;
        Ok(written)
    }

    /// Calls `visit` with each block's decompressed bytes in order, stopping when it returns
    /// false. Streamed rather than concatenated: these bundles decompress to several GB, and
    /// a reader that only wants the serialized file at the front should not pay for the rest.
    pub fn for_each_block(
        &mut self,
        mut visit: impl FnMut(usize, &[u8]) -> io::Result<bool>,
    ) -> io::Result<()> {
        for i in 0..self.blocks.len() {
            let (compressed, uncompressed, flags) = {
                let b = &self.blocks[i];
                (b.compressed as usize, b.uncompressed as usize, b.flags)
            };
            let raw = read_exact(&mut self.reader, compressed)?;
            let data = decompress(&raw, uncompressed, (flags & 0x3f) as u32)?;
            if !visit(i, &data)? {
                break;
            }
        }
        Ok(())
    }
}

fn decompress(input: &[u8], expected: usize, compression: u32) -> io::Result<Vec<u8>> {
    match compression {
        0 => Ok(input.to_vec()),
        // 2 and 3 are LZ4 and LZ4HC; both decode as plain LZ4 blocks.
        2 | 3 => lz4_flex::block::decompress(input, expected)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string())),
        other => Err(io::Error::new(
            io::ErrorKind::Unsupported,
            format!("block compression {other} is not supported"),
        )),
    }
}
