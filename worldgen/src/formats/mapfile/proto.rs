//! `ProtoBuf.WorldData` — the payload inside the LZ4 stream. Both directions are transcribed from
//! the SilentOrbit-generated `Serialize`/`Deserialize` in `Rust.Data.dll`.
//!
//! Two quirks decide byte-exactness and neither is standard protobuf:
//!
//! - Nested `MapData`/`PrefabData`/`PathData` lengths are written into a **fixed 5-byte** slot
//!   (`stream.GetRange(5)`), padded with continuation bits and a trailing zero group. A minimal
//!   varint there produces a valid but different file.
//! - `VectorData` lengths get a **1-byte** slot, so a vector is never longer than 127 bytes.
//!
//! Zero-valued scalar fields are omitted, so a vector of all zeroes serialises to an empty
//! message and a prefab at the origin omits `position` entirely.

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Vector {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

#[derive(Debug, Default, Clone)]
pub struct MapData {
    pub name: String,
    pub data: Vec<u8>,
}

#[derive(Debug, Default, Clone)]
pub struct PrefabData {
    pub category: String,
    pub id: u32,
    pub position: Vector,
    pub rotation: Vector,
    pub scale: Vector,
}

#[derive(Debug, Default, Clone)]
pub struct PathData {
    pub name: String,
    pub spline: bool,
    pub start: bool,
    pub end: bool,
    pub width: f32,
    pub inner_padding: f32,
    pub outer_padding: f32,
    pub inner_fade: f32,
    pub outer_fade: f32,
    pub random_scale: f32,
    pub mesh_offset: f32,
    pub terrain_offset: f32,
    pub splat: i32,
    pub topology: i32,
    pub nodes: Vec<Vector>,
    pub hierarchy: i32,
}

#[derive(Debug, Default, Clone)]
pub struct WorldData {
    pub size: u32,
    pub maps: Vec<MapData>,
    pub prefabs: Vec<PrefabData>,
    pub paths: Vec<PathData>,
}

impl WorldData {
    #[cfg(test)]
    pub(crate) fn map(&self, name: &str) -> Option<&[u8]> {
        self.maps.iter().find(|m| m.name == name).map(|m| m.data.as_slice())
    }
}

fn varint(out: &mut Vec<u8>, mut value: u64) {
    loop {
        let byte = (value & 0x7F) as u8;
        value >>= 7;
        out.push(byte | if value != 0 { 0x80 } else { 0 });
        if value == 0 {
            return;
        }
    }
}

fn bytes(out: &mut Vec<u8>, value: &[u8]) {
    varint(out, value.len() as u64);
    out.extend_from_slice(value);
}

fn single(out: &mut Vec<u8>, value: f32) {
    out.extend_from_slice(&value.to_le_bytes());
}

/// Reserves `width` bytes for a length that is only known once the submessage is written.
fn reserve(out: &mut Vec<u8>, width: usize) -> usize {
    let at = out.len();
    out.resize(at + width, 0);
    at
}

/// Backfills a reserved 5-byte slot the way `WorldData.Serialize` does: minimal varint, then the
/// last written byte gets a continuation bit, groups are padded with 0x80 and the fifth byte is 0.
fn backfill5(out: &mut [u8], at: usize, value: u32) {
    let mut encoded = Vec::new();
    varint(&mut encoded, value as u64);
    let mut n = encoded.len();
    out[at..at + n].copy_from_slice(&encoded);
    if n < 5 {
        out[at + n - 1] |= 0x80;
        while n < 4 {
            out[at + n] = 0x80;
            n += 1;
        }
        out[at + 4] = 0;
    }
}

fn backfill1(out: &mut [u8], at: usize, value: u32) {
    assert!(value <= 127, "submessage of {value} bytes does not fit a 1-byte length prefix");
    out[at] = value as u8;
}

fn write_vector(out: &mut Vec<u8>, v: &Vector) {
    if v.x != 0.0 {
        out.push(13);
        single(out, v.x);
    }
    if v.y != 0.0 {
        out.push(21);
        single(out, v.y);
    }
    if v.z != 0.0 {
        out.push(29);
        single(out, v.z);
    }
}

/// Tag, 1-byte length slot, body. Used for every `VectorData` field.
fn write_vector_field(out: &mut Vec<u8>, tag: u8, v: &Vector) {
    out.push(tag);
    let slot = reserve(out, 1);
    let start = out.len();
    write_vector(out, v);
    let len = (out.len() - start) as u32;
    backfill1(out, slot, len);
}

fn write_map(out: &mut Vec<u8>, m: &MapData) {
    out.push(10);
    bytes(out, m.name.as_bytes());
    out.push(18);
    bytes(out, &m.data);
}

fn write_prefab(out: &mut Vec<u8>, p: &PrefabData) {
    out.push(10);
    bytes(out, p.category.as_bytes());
    if p.id != 0 {
        out.push(16);
        varint(out, p.id as u64);
    }
    for (tag, v) in [(26u8, &p.position), (34, &p.rotation), (42, &p.scale)] {
        if *v != Vector::default() {
            write_vector_field(out, tag, v);
        }
    }
}

fn write_path(out: &mut Vec<u8>, p: &PathData) {
    out.push(10);
    bytes(out, p.name.as_bytes());
    for (tag, flag) in [(16u8, p.spline), (24, p.start), (32, p.end)] {
        if flag {
            out.push(tag);
            out.push(1);
        }
    }
    for (tag, value) in [
        (45u8, p.width),
        (53, p.inner_padding),
        (61, p.outer_padding),
        (69, p.inner_fade),
        (77, p.outer_fade),
        (85, p.random_scale),
        (93, p.mesh_offset),
        (101, p.terrain_offset),
    ] {
        if value != 0.0 {
            out.push(tag);
            single(out, value);
        }
    }
    if p.splat != 0 {
        out.push(104);
        varint(out, p.splat as i64 as u64);
    }
    if p.topology != 0 {
        out.push(112);
        varint(out, p.topology as i64 as u64);
    }
    for node in &p.nodes {
        write_vector_field(out, 122, node);
    }
    if p.hierarchy != 0 {
        out.push(128);
        out.push(1);
        varint(out, p.hierarchy as i64 as u64);
    }
}

pub(crate) fn serialize(world: &WorldData) -> Vec<u8> {
    let mut out = Vec::new();
    if world.size != 0 {
        out.push(8);
        varint(&mut out, world.size as u64);
    }
    for m in &world.maps {
        out.push(18);
        let slot = reserve(&mut out, 5);
        let start = out.len();
        write_map(&mut out, m);
        let len = (out.len() - start) as u32;
        backfill5(&mut out, slot, len);
    }
    for p in &world.prefabs {
        out.push(26);
        let slot = reserve(&mut out, 5);
        let start = out.len();
        write_prefab(&mut out, p);
        let len = (out.len() - start) as u32;
        backfill5(&mut out, slot, len);
    }
    for p in &world.paths {
        out.push(34);
        let slot = reserve(&mut out, 5);
        let start = out.len();
        write_path(&mut out, p);
        let len = (out.len() - start) as u32;
        backfill5(&mut out, slot, len);
    }
    out
}
