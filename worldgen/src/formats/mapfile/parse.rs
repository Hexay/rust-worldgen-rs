//! Reading `ProtoBuf.WorldData` back. Unknown fields are skipped by wire type, so a field the game
//! adds later shows up as a round-trip difference rather than a parse error — which is the
//! failure we want, not a crash.

use super::proto::{MapData, PathData, PrefabData, Vector, WorldData};

struct Reader<'a> {
    buf: &'a [u8],
    at: usize,
}

enum Field<'a> {
    Varint(u64),
    Fixed32(u32),
    Bytes(&'a [u8]),
}

impl<'a> Reader<'a> {
    fn varint(&mut self) -> Result<u64, String> {
        let (mut value, mut shift) = (0u64, 0u32);
        loop {
            let byte = *self.buf.get(self.at).ok_or("truncated varint")?;
            self.at += 1;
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

    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let slice = self.buf.get(self.at..self.at + n).ok_or("truncated field")?;
        self.at += n;
        Ok(slice)
    }

    fn next(&mut self) -> Option<Result<(u32, Field<'a>), String>> {
        if self.at >= self.buf.len() {
            return None;
        }
        Some((|| {
            let tag = self.varint()?;
            let number = (tag >> 3) as u32;
            let field = match tag & 7 {
                0 => Field::Varint(self.varint()?),
                1 => Field::Varint(u64::from_le_bytes(self.take(8)?.try_into().unwrap())),
                2 => {
                    let len = self.varint()? as usize;
                    Field::Bytes(self.take(len)?)
                }
                5 => Field::Fixed32(u32::from_le_bytes(self.take(4)?.try_into().unwrap())),
                other => return Err(format!("bad wire type {other}")),
            };
            Ok((number, field))
        })())
    }
}

impl<'a> Field<'a> {
    fn u64(&self) -> u64 {
        match self {
            Field::Varint(v) => *v,
            Field::Fixed32(v) => *v as u64,
            Field::Bytes(_) => 0,
        }
    }

    fn f32(&self) -> f32 {
        match self {
            Field::Fixed32(v) => f32::from_bits(*v),
            _ => 0.0,
        }
    }

    fn slice(&self) -> &'a [u8] {
        match self {
            Field::Bytes(b) => b,
            _ => &[],
        }
    }

    fn string(&self) -> Result<String, String> {
        String::from_utf8(self.slice().to_vec()).map_err(|_| "field is not utf-8".to_string())
    }
}

fn vector(buf: &[u8]) -> Result<Vector, String> {
    let mut v = Vector::default();
    let mut r = Reader { buf, at: 0 };
    while let Some(field) = r.next() {
        let (number, field) = field?;
        match number {
            1 => v.x = field.f32(),
            2 => v.y = field.f32(),
            3 => v.z = field.f32(),
            _ => {}
        }
    }
    Ok(v)
}

fn map(buf: &[u8]) -> Result<MapData, String> {
    let mut m = MapData::default();
    let mut r = Reader { buf, at: 0 };
    while let Some(field) = r.next() {
        let (number, field) = field?;
        match number {
            1 => m.name = field.string()?,
            2 => m.data = field.slice().to_vec(),
            _ => {}
        }
    }
    Ok(m)
}

fn prefab(buf: &[u8]) -> Result<PrefabData, String> {
    let mut p = PrefabData::default();
    let mut r = Reader { buf, at: 0 };
    while let Some(field) = r.next() {
        let (number, field) = field?;
        match number {
            1 => p.category = field.string()?,
            2 => p.id = field.u64() as u32,
            3 => p.position = vector(field.slice())?,
            4 => p.rotation = vector(field.slice())?,
            5 => p.scale = vector(field.slice())?,
            _ => {}
        }
    }
    Ok(p)
}

fn path(buf: &[u8]) -> Result<PathData, String> {
    let mut p = PathData::default();
    let mut r = Reader { buf, at: 0 };
    while let Some(field) = r.next() {
        let (number, field) = field?;
        match number {
            1 => p.name = field.string()?,
            2 => p.spline = field.u64() != 0,
            3 => p.start = field.u64() != 0,
            4 => p.end = field.u64() != 0,
            5 => p.width = field.f32(),
            6 => p.inner_padding = field.f32(),
            7 => p.outer_padding = field.f32(),
            8 => p.inner_fade = field.f32(),
            9 => p.outer_fade = field.f32(),
            10 => p.random_scale = field.f32(),
            11 => p.mesh_offset = field.f32(),
            12 => p.terrain_offset = field.f32(),
            13 => p.splat = field.u64() as i32,
            14 => p.topology = field.u64() as i32,
            15 => p.nodes.push(vector(field.slice())?),
            16 => p.hierarchy = field.u64() as i32,
            _ => {}
        }
    }
    Ok(p)
}

/// Walks the top-level fields as far as they go, returning each `(field number, body)` and how
/// many bytes were consumed. A payload that stops mid-field is a truncated file, not a bad reader
/// — this is what tells the two apart.
pub fn scan(payload: &[u8]) -> (Vec<(u32, &[u8])>, usize) {
    let mut found = Vec::new();
    let mut r = Reader { buf: payload, at: 0 };
    loop {
        let at = r.at;
        match r.next() {
            Some(Ok((number, field))) => found.push((number, field.slice())),
            _ => return (found, at),
        }
    }
}

/// One `MapData` out of a scanned field-2 body.
pub fn map_data(buf: &[u8]) -> Result<MapData, String> {
    map(buf)
}

pub(crate) fn world(payload: &[u8]) -> Result<WorldData, String> {
    let mut w = WorldData::default();
    let mut r = Reader { buf: payload, at: 0 };
    while let Some(field) = r.next() {
        let (number, field) = field?;
        match number {
            1 => w.size = field.u64() as u32,
            2 => w.maps.push(map(field.slice())?),
            3 => w.prefabs.push(prefab(field.slice())?),
            4 => w.paths.push(path(field.slice())?),
            _ => {}
        }
    }
    Ok(w)
}
