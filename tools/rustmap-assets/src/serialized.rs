//! Object table of a Unity `SerializedFile`.
//!
//! Rust's bundles ship type trees, and this reads them: the object table gives every
//! object's class, byte range and path id, and `types` carries the tree that `object::read`
//! needs to turn those bytes into values.

use crate::typetree::{self, Node, TypeInfo};
use std::io::{self, Read, Seek, SeekFrom};

/// Unity class ids, of which we care about very few.
pub const CLASS_TEXTURE2D: i32 = 28;
pub const CLASS_MESH: i32 = 43;
pub const CLASS_MATERIAL: i32 = 21;
pub const CLASS_ASSETBUNDLE: i32 = 142;

pub struct Object {
    pub path_id: i64,
    /// Absolute position in the file, already offset by the data section.
    pub start: u64,
    pub size: u32,
    pub class_id: i32,
    /// Index into `SerializedFile::types`, which carries this object's type tree.
    pub type_index: usize,
}

pub struct SerializedFile {
    pub version: u32,
    pub unity_version: String,
    pub objects: Vec<Object>,
    pub types: Vec<TypeInfo>,
    /// Bundles this file references. A PPtr's fileID indexes this list, 1-based; 0 means
    /// the pointer is local. Without it an external reference just looks like a dead id.
    pub externals: Vec<String>,
    /// Where the file starts in the stream — Unity aligns relative to this.
    pub base: u64,
    /// How far past its stated node offset this file was actually found. Every node in the
    /// bundle is short by the same amount, so a `.resS` payload starts at
    /// `node.offset + skew` — that is where mesh vertices and streamed texture pixels are.
    /// Measured, not assumed: +14 in content.bundle, +5 in monuments.bundle.
    pub skew: u64,
}

impl SerializedFile {
    /// The type tree for an object, empty if the file was built without trees.
    pub fn nodes(&self, o: &Object) -> &[Node] {
        self.types.get(o.type_index).map(|t| t.nodes.as_slice()).unwrap_or(&[])
    }
}

struct Le<R>(R);

impl<R: Read> Le<R> {
    fn u32(&mut self) -> io::Result<u32> {
        let mut b = [0u8; 4];
        self.0.read_exact(&mut b)?;
        Ok(u32::from_le_bytes(b))
    }
    fn i32(&mut self) -> io::Result<i32> {
        Ok(self.u32()? as i32)
    }
    fn i64(&mut self) -> io::Result<i64> {
        let mut b = [0u8; 8];
        self.0.read_exact(&mut b)?;
        Ok(i64::from_le_bytes(b))
    }
    fn be_u32(&mut self) -> io::Result<u32> {
        let mut b = [0u8; 4];
        self.0.read_exact(&mut b)?;
        Ok(u32::from_be_bytes(b))
    }
    fn be_i64(&mut self) -> io::Result<i64> {
        let mut b = [0u8; 8];
        self.0.read_exact(&mut b)?;
        Ok(i64::from_be_bytes(b))
    }
    fn u16(&mut self) -> io::Result<u16> {
        let mut b = [0u8; 2];
        self.0.read_exact(&mut b)?;
        Ok(u16::from_le_bytes(b))
    }
    fn u8(&mut self) -> io::Result<u8> {
        let mut b = [0u8; 1];
        self.0.read_exact(&mut b)?;
        Ok(b[0])
    }
    fn skip(&mut self, n: usize) -> io::Result<()> {
        io::copy(&mut self.0.by_ref().take(n as u64), &mut io::sink())?;
        Ok(())
    }
    fn cstring(&mut self) -> io::Result<String> {
        let mut out = Vec::new();
        loop {
            let c = self.u8()?;
            if c == 0 {
                break;
            }
            out.push(c);
        }
        Ok(String::from_utf8_lossy(&out).into_owned())
    }
}

/// Furthest the header is searched for past the node offset. In practice it has been
/// found at +5 — the decompressed stream carries a short prefix the node table does not
/// account for, and the node table's own total overruns the block by 12 bytes. Rather
/// than bake in an offset nobody can explain, the header is located by checking that its
/// recorded file size matches the node's.
const HEADER_SEARCH: u64 = 64;

/// `base` is where the node table says this file starts; `node_size` is that node's size,
/// which is what makes the located header verifiable rather than merely plausible.
pub fn read<R: Read + Seek>(
    reader: &mut R,
    node_offset: u64,
    node_size: u64,
) -> io::Result<SerializedFile> {
    let base = node_offset;
    let mut start = None;
    for candidate in 0..HEADER_SEARCH {
        reader.seek(SeekFrom::Start(base + candidate))?;
        let mut head = [0u8; 32];
        if reader.read_exact(&mut head).is_err() {
            break;
        }
        let version = u32::from_be_bytes([head[8], head[9], head[10], head[11]]);
        let file_size = i64::from_be_bytes([
            head[24], head[25], head[26], head[27], head[28], head[29], head[30], head[31],
        ]);
        if (17..=99).contains(&version) && file_size as u64 == node_size {
            start = Some(base + candidate);
            break;
        }
    }
    let Some(start) = start else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "no serialized file header whose recorded size matches the node",
        ));
    };

    reader.seek(SeekFrom::Start(start))?;
    let mut r = Le(&mut *reader);

    // Legacy header: since version 22 every field but the version is written as zero and
    // the real values follow below.
    let _metadata_size = r.u32()?;
    let _file_size = r.u32()?;
    let version = u32::from_be_bytes({
        let mut b = [0u8; 4];
        r.0.read_exact(&mut b)?;
        b
    });
    let _data_offset = r.u32()?;

    if version < 22 {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            format!("serialized file version {version} is older than this reader supports"),
        ));
    }

    let _endianness = r.u8()?;
    r.skip(3)?; // reserved
    // The header is big-endian; everything from the version string onward follows the
    // file's own endianness, which is little for every platform build here. Reading
    // these three with the little-endian helpers byte-swaps the data offset into a
    // nonsense value and puts every object thousands of petabytes into the file.
    let _metadata_size = r.be_u32()?;
    let _file_size = r.be_i64()?;
    let data_offset = r.be_i64()?;
    let _unknown = r.be_i64()?;
    let base = start;

    let unity_version = r.cstring()?;
    let _target_platform = r.i32()?;
    let type_tree_enabled = r.u8()? != 0;

    let type_count = r.u32()?;
    let mut types = Vec::with_capacity(type_count as usize);
    for _ in 0..type_count {
        types.push(read_type(&mut r, type_tree_enabled, false)?);
    }

    let object_count = r.u32()?;
    let mut objects = Vec::with_capacity(object_count as usize);
    for _ in 0..object_count {
        align(&mut r, base)?;
        let path_id = r.i64()?;
        let raw = r.i64()? as u64;
        let start = raw as u64 + data_offset as u64 + base;
        let size = r.u32()?;
        let type_index = r.i32()? as usize;
        let class_id = types.get(type_index).map(|t| t.class_id).unwrap_or(-1);
        objects.push(Object { path_id, start, size, class_id, type_index });
    }

    // Script types, then the external file list. Both sit after the object table.
    let script_count = r.u32()?;
    for _ in 0..script_count {
        r.i32()?;
        align(&mut r, base)?;
        r.i64()?;
    }
    let external_count = r.u32()?;
    let mut externals = Vec::with_capacity(external_count as usize);
    for _ in 0..external_count {
        let _temp_empty = r.cstring()?;
        r.skip(16)?; // guid
        let _type = r.i32()?;
        externals.push(r.cstring()?);
    }

    Ok(SerializedFile {
        version,
        unity_version,
        objects,
        types,
        externals,
        base,
        skew: start - node_offset,
    })
}

/// Reads one type entry: its class id and, when present, its type tree.
fn read_type<R: Read + Seek>(
    r: &mut Le<&mut R>,
    type_tree_enabled: bool,
    is_ref: bool,
) -> io::Result<TypeInfo> {
    let class_id = r.i32()?;
    let _is_stripped = r.u8()?;
    let script_type_index = r.u16()? as i16;
    if (is_ref && script_type_index >= 0) || class_id == 114 {
        r.skip(16)?; // script id hash
    }
    r.skip(16)?; // old type hash

    let mut nodes = Vec::new();
    if type_tree_enabled {
        let node_count = r.u32()? as usize;
        let string_size = r.u32()? as usize;
        nodes = typetree::read_nodes(&mut r.0, node_count, string_size)?;
        if !is_ref {
            let dependencies = r.u32()? as usize;
            r.skip(dependencies * 4)?;
        }
    }
    Ok(TypeInfo { class_id, nodes })
}

/// The object table aligns each entry to four bytes relative to the file start.
fn align<R: Read + Seek>(r: &mut Le<&mut R>, base: u64) -> io::Result<()> {
    let pos = r.0.stream_position()? - base;
    let pad = (4 - (pos % 4)) % 4;
    if pad > 0 {
        r.skip(pad as usize)?;
    }
    Ok(())
}
