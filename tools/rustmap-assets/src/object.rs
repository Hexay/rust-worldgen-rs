//! Reads an object's bytes into a value tree, driven by its type tree.
//!
//! This replaces hand-derived layouts: given the tree, any class can be read without
//! knowing its fields in advance. Alignment is the whole game — every field may demand a
//! four-byte boundary measured from the start of the serialized file, and one missed pad
//! shifts everything after it into nonsense.

use crate::typetree::Node;
use std::collections::BTreeMap;
use std::io::{self, Read, Seek, SeekFrom};

#[derive(Debug, Clone)]
pub enum Value {
    Int(i64),
    Float(f64),
    Bool(bool),
    Str(String),
    Bytes(Vec<u8>),
    Array(Vec<Value>),
    Map(BTreeMap<String, Value>),
    /// fileID and pathID; the pathID is what joins to the object table.
    Pptr(i32, i64),
}

impl Value {
    pub fn get(&self, name: &str) -> Option<&Value> {
        match self {
            Value::Map(m) => m.get(name),
            _ => None,
        }
    }
    /// Follows a dotted path, stepping through maps only.
    pub fn path(&self, path: &str) -> Option<&Value> {
        path.split('.').try_fold(self, |v, key| v.get(key))
    }
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Value::Int(i) => Some(*i),
            Value::Bool(b) => Some(*b as i64),
            _ => None,
        }
    }
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Float(f) => Some(*f),
            Value::Int(i) => Some(*i as f64),
            _ => None,
        }
    }
    pub fn as_array(&self) -> Option<&[Value]> {
        match self {
            Value::Array(a) => Some(a),
            _ => None,
        }
    }
    pub fn as_bytes(&self) -> Option<&[u8]> {
        match self {
            Value::Bytes(b) => Some(b),
            _ => None,
        }
    }
    pub fn as_pptr(&self) -> Option<i64> {
        match self {
            Value::Pptr(_, id) => Some(*id),
            _ => None,
        }
    }
    /// A non-null reference to another asset. Null PPtrs are pathId 0 and are common —
    /// a material declares every texture slot its shader has, most of them unused.
    pub fn as_asset_ref(&self) -> Option<AssetRef> {
        match self {
            Value::Pptr(_, 0) => None,
            Value::Pptr(file_id, path_id) => Some(AssetRef { file_id: *file_id, path_id: *path_id }),
            _ => None,
        }
    }
}

/// A pointer to an asset, possibly in another serialized file: `file_id` indexes
/// `SerializedFile::externals` 1-based, and 0 means this file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct AssetRef {
    pub file_id: i32,
    pub path_id: i64,
}

struct Cursor<'a, T: Read + Seek> {
    file: &'a mut T,
    base: u64,
    /// Hard stop, so a misparse fails instead of reading through the whole file.
    end: u64,
}

impl<T: Read + Seek> Cursor<'_, T> {
    fn take(&mut self, n: usize) -> io::Result<Vec<u8>> {
        if self.file.stream_position()? + n as u64 > self.end {
            return Err(bad("read past the end of the object"));
        }
        let mut b = vec![0u8; n];
        self.file.read_exact(&mut b)?;
        Ok(b)
    }
    fn align(&mut self) -> io::Result<()> {
        let pos = self.file.stream_position()? - self.base;
        let pad = (4 - (pos % 4)) % 4;
        if pad > 0 {
            self.file.seek(SeekFrom::Current(pad as i64))?;
        }
        Ok(())
    }
}

fn bad(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.to_string())
}

/// Indices of `nodes[at]`'s direct children.
fn children(nodes: &[Node], at: usize) -> Vec<usize> {
    let level = nodes[at].level;
    let mut out = Vec::new();
    for (i, n) in nodes.iter().enumerate().skip(at + 1) {
        if n.level <= level {
            break;
        }
        if n.level == level + 1 {
            out.push(i);
        }
    }
    out
}

pub fn read<T: Read + Seek>(
    file: &mut T,
    nodes: &[Node],
    start: u64,
    size: u32,
    base: u64,
) -> io::Result<Value> {
    if nodes.is_empty() {
        return Err(bad("object has no type tree"));
    }
    file.seek(SeekFrom::Start(start))?;
    let mut c = Cursor { file, base, end: start + size as u64 };
    read_node(&mut c, nodes, 0)
}

fn read_node<T: Read + Seek>(c: &mut Cursor<T>, nodes: &[Node], at: usize) -> io::Result<Value> {
    let node = &nodes[at];
    let kids = children(nodes, at);

    let value = match node.type_name.as_str() {
        "SInt8" => Value::Int(c.take(1)?[0] as i8 as i64),
        "UInt8" | "char" => Value::Int(c.take(1)?[0] as i64),
        "bool" => Value::Bool(c.take(1)?[0] != 0),
        "SInt16" | "short" => Value::Int(i16::from_le_bytes(fixed(c.take(2)?)) as i64),
        "UInt16" | "unsigned short" => Value::Int(u16::from_le_bytes(fixed(c.take(2)?)) as i64),
        "SInt32" | "int" | "Type*" => Value::Int(i32::from_le_bytes(fixed(c.take(4)?)) as i64),
        "UInt32" | "unsigned int" => Value::Int(u32::from_le_bytes(fixed(c.take(4)?)) as i64),
        "SInt64" | "long long" | "FileSize" => Value::Int(i64::from_le_bytes(fixed(c.take(8)?))),
        "UInt64" | "unsigned long long" => {
            Value::Int(u64::from_le_bytes(fixed(c.take(8)?)) as i64)
        }
        "float" => Value::Float(f32::from_le_bytes(fixed(c.take(4)?)) as f64),
        "double" => Value::Float(f64::from_le_bytes(fixed(c.take(8)?))),
        "string" => {
            // A string is an Array child holding chars; its length is always aligned after.
            let len = i32::from_le_bytes(fixed(c.take(4)?));
            if !(0..=1 << 24).contains(&len) {
                return Err(bad("implausible string length"));
            }
            let b = c.take(len as usize)?;
            c.align()?;
            Value::Str(String::from_utf8_lossy(&b).into_owned())
        }
        "TypelessData" => {
            let len = i32::from_le_bytes(fixed(c.take(4)?));
            if !(0..=1 << 30).contains(&len) {
                return Err(bad("implausible byte array length"));
            }
            Value::Bytes(c.take(len as usize)?)
        }
        "map" => {
            // map -> Array -> pair; read as an array of pairs, then key off `first`.
            let array = read_array(c, nodes, kids[0])?;
            let mut out = BTreeMap::new();
            for entry in array {
                let key = match entry.get("first") {
                    Some(Value::Str(s)) => s.clone(),
                    Some(Value::Int(i)) => i.to_string(),
                    _ => continue,
                };
                if let Some(v) = entry.get("second") {
                    out.insert(key, v.clone());
                }
            }
            Value::Map(out)
        }
        _ if !kids.is_empty() && nodes[kids[0]].type_name == "Array" => {
            read_array_or_bytes(c, nodes, kids[0])?
        }
        _ if node.type_name.starts_with("PPtr<") => {
            let file_id = i32::from_le_bytes(fixed(c.take(4)?));
            let path_id = i64::from_le_bytes(fixed(c.take(8)?));
            Value::Pptr(file_id, path_id)
        }
        _ => {
            let mut out = BTreeMap::new();
            for k in kids {
                out.insert(nodes[k].name.clone(), read_node(c, nodes, k)?);
            }
            Value::Map(out)
        }
    };

    if node.aligns() {
        c.align()?;
    }
    Ok(value)
}

/// Arrays of a one-byte element are kept as bytes rather than one `Value` each. A mesh's
/// index buffer is a byte vector hundreds of thousands long, and boxing it per element
/// costs more memory than the whole mesh.
fn read_array_or_bytes<T: Read + Seek>(
    c: &mut Cursor<T>,
    nodes: &[Node],
    array: usize,
) -> io::Result<Value> {
    let kids = children(nodes, array);
    let byte_element = kids
        .get(1)
        .map(|&k| matches!(nodes[k].type_name.as_str(), "UInt8" | "SInt8" | "char"))
        .unwrap_or(false);
    if !byte_element {
        return Ok(Value::Array(read_array(c, nodes, array)?));
    }
    let count = i32::from_le_bytes(fixed(c.take(4)?));
    if !(0..=1 << 30).contains(&count) {
        return Err(bad("implausible byte array length"));
    }
    let bytes = c.take(count as usize)?;
    // The element's own align flag applies once at the end of the run, not per element.
    if nodes[array].aligns() || nodes[kids[1]].aligns() {
        c.align()?;
    }
    Ok(Value::Bytes(bytes))
}

/// An Array node has two children: the size, then the element template.
fn read_array<T: Read + Seek>(
    c: &mut Cursor<T>,
    nodes: &[Node],
    array: usize,
) -> io::Result<Vec<Value>> {
    let kids = children(nodes, array);
    if kids.len() < 2 {
        return Err(bad("array node is missing its size or element type"));
    }
    let count = i32::from_le_bytes(fixed(c.take(4)?));
    if !(0..=1 << 26).contains(&count) {
        return Err(bad("implausible array length"));
    }
    let mut out = Vec::with_capacity(count.min(1024) as usize);
    for _ in 0..count {
        out.push(read_node(c, nodes, kids[1])?);
    }
    if nodes[array].aligns() {
        c.align()?;
    }
    Ok(out)
}

fn fixed<const N: usize>(v: Vec<u8>) -> [u8; N] {
    let mut out = [0u8; N];
    out.copy_from_slice(&v);
    out
}
