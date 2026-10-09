//! `procobj-objects.bin` — every `AddToHeightMap` object one run cast, so the height half of
//! `ProcessProceduralObjects` can be re-run offline against the capture's own boundary.
//!
//! A trace-free `generate` takes minutes and gigabytes to reach order 172; the stage replay cannot
//! reach it at all, since it has neither the port's placements nor the mesh stages' chunks. Once
//! every stage before 172 is bit-exact, the game's `-in` snapshot IS the port's input, so these
//! objects plus that snapshot reproduce the stage exactly. Each spawned object also carries its
//! placement and prefab chain, so a pose or scale variant is recomputed here rather than needing
//! another `generate`. Written under `MAPX_PROCOBJ_DUMP=<dir>`; see `tests.rs` for the replay.

use std::path::PathBuf;

use crate::formats::bake::height_maps::Level;
#[cfg(test)]
use crate::formats::le;
use crate::unity::physx::Object;
#[cfg(test)]
use crate::unity::physx::Collider;
use crate::unity::quat::quat;
use crate::unity::{v3, Vec3};

/// Leads a file whose levels carry position too; `POD2` levels stop at scale, and a file with
/// neither header predates placements altogether.
const MAGIC: &[u8; 4] = b"POD3";
#[cfg(test)]
const MAGIC_V2: &[u8; 4] = b"POD2";

/// The objects one run cast, with the local box each one's bounds came from.
#[cfg(test)]
pub(crate) struct Recorded {
    pub(crate) object: Object,
    pub(crate) lo: Vec3,
    pub(crate) hi: Vec3,
    /// The spawn as the root level; `None` for a mesh-stage chunk or an earlier-layout file.
    pub(crate) placement: Option<Level>,
    /// Top-down levels below the prefab root.
    pub(crate) chain: Vec<Level>,
}

/// Accumulates records when `dir` (`Debug::procobj_dump`) is set; a no-op otherwise.
pub(crate) struct Dump {
    dir: Option<PathBuf>,
    file: &'static str,
    bytes: Vec<u8>,
}

fn put_floats(b: &mut Vec<u8>, floats: &[f32]) {
    b.extend(floats.iter().flat_map(|f| f.to_le_bytes()));
}

impl Dump {
    pub(crate) fn new(dir: Option<PathBuf>) -> Dump {
        Dump::named(dir, "procobj-objects.bin")
    }

    /// The same layout under another name — the water half's `procobj-water-objects.bin`.
    pub(crate) fn named(dir: Option<PathBuf>, file: &'static str) -> Dump {
        Dump { bytes: if dir.is_some() { MAGIC.to_vec() } else { Vec::new() }, dir, file }
    }

    pub(crate) fn push(&mut self, object: &Object, lo: Vec3, hi: Vec3, placement: Option<Level>, chain: &[Level]) {
        if self.dir.is_none() {
            return;
        }
        let b = &mut self.bytes;
        b.extend((object.name.len() as u32).to_le_bytes());
        b.extend(object.name.as_bytes());
        let r = object.rotation;
        let mut floats = vec![object.position.x, object.position.y, object.position.z, r.x, r.y, r.z, r.w];
        floats.extend([object.scale.x, object.scale.y, object.scale.z]);
        floats.extend(object.local_to_world.iter().flatten());
        floats.extend(object.world_to_local.iter().flatten());
        let (min, max) = object.bounds;
        floats.extend([min.x, min.y, min.z, max.x, max.y, max.z, lo.x, lo.y, lo.z, hi.x, hi.y, hi.z]);
        put_floats(b, &floats);
        b.extend((object.vertices.len() as u32).to_le_bytes());
        b.extend(object.vertices.iter().flat_map(|v| [v.x, v.y, v.z]).flat_map(f32::to_le_bytes));
        b.extend((object.indices.len() as u32).to_le_bytes());
        b.extend(object.indices.iter().flat_map(|i| i.to_le_bytes()));
        let level = |l: Level| {
            let (q, s, p) = (l.rotation, l.scale, l.position);
            [q.x, q.y, q.z, q.w, s.x, s.y, s.z, p.x, p.y, p.z]
        };
        let identity = Level { rotation: quat(0.0, 0.0, 0.0, 1.0), scale: v3(1.0, 1.0, 1.0), position: v3(0.0, 0.0, 0.0) };
        b.push(placement.is_some() as u8);
        put_floats(b, &level(placement.unwrap_or(identity)));
        b.extend((chain.len() as u32).to_le_bytes());
        for &l in chain {
            put_floats(b, &level(l));
        }
    }

    pub(crate) fn finish(self) {
        let Some(dir) = self.dir else { return };
        let path = dir.join(self.file);
        if let Err(e) = std::fs::write(&path, &self.bytes) {
            crate::say_err!("  {}: {e}", path.display());
        }
    }
}

#[cfg(test)]
struct Cursor<'a> {
    bytes: &'a [u8],
    at: usize,
}

#[cfg(test)]
impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let slice = self.bytes.get(self.at..self.at + n).ok_or("truncated procobj-objects.bin")?;
        self.at += n;
        Ok(slice)
    }

    fn count(&mut self) -> Result<usize, String> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()) as usize)
    }

    fn floats(&mut self, n: usize) -> Result<Vec<f32>, String> {
        Ok(le::values(self.take(4 * n)?, f32::from_le_bytes).collect())
    }

    /// Ten floats, or seven from a `POD2` file, whose levels carry no position.
    fn level(&mut self, width: usize) -> Result<Level, String> {
        let f = self.floats(width)?;
        let position = if width == 10 { v3(f[7], f[8], f[9]) } else { v3(0.0, 0.0, 0.0) };
        Ok(Level { rotation: quat(f[0], f[1], f[2], f[3]), scale: v3(f[4], f[5], f[6]), position })
    }
}

#[cfg(test)]
pub(crate) fn read(bytes: &[u8]) -> Result<Vec<Recorded>, String> {
    let width = if bytes.starts_with(MAGIC) { 10 } else if bytes.starts_with(MAGIC_V2) { 7 } else { 0 };
    let current = width > 0;
    let mut cur = Cursor { bytes, at: if current { MAGIC.len() } else { 0 } };
    let mut out = Vec::new();
    while cur.at < bytes.len() {
        let len = cur.count()?;
        let name = String::from_utf8_lossy(cur.take(len)?).into_owned();
        let f = cur.floats(54)?;
        let nv = cur.count()?;
        let vertices = cur.floats(3 * nv)?.as_chunks::<3>().0.iter().map(|&[x, y, z]| v3(x, y, z)).collect();
        let ni = cur.count()?;
        let indices = le::values(cur.take(4 * ni)?, u32::from_le_bytes).collect();
        let (placement, chain) = if current {
            let has = cur.take(1)?[0] != 0;
            let placement = cur.level(width)?;
            let n = cur.count()?;
            let chain = (0..n).map(|_| cur.level(width)).collect::<Result<Vec<_>, _>>()?;
            (has.then_some(placement), chain)
        } else {
            (None, Vec::new())
        };
        let matrix = |o: usize| std::array::from_fn(|r| std::array::from_fn(|c| f[o + r * 4 + c]));
        out.push(Recorded {
            object: Object {
                index: -1,
                name,
                collider: Collider::Mesh,
                position: v3(f[0], f[1], f[2]),
                rotation: quat(f[3], f[4], f[5], f[6]),
                scale: v3(f[7], f[8], f[9]),
                exact_scale: None,
                local_to_world: matrix(10),
                world_to_local: matrix(26),
                bounds: (v3(f[42], f[43], f[44]), v3(f[45], f[46], f[47])),
                // Not dumped; the replay's bounds rule recomputes it.
                bounds_size: v3(f[45] - f[42], f[46] - f[43], f[47] - f[44]),
                vertices,
                indices,
            },
            lo: v3(f[48], f[49], f[50]),
            hi: v3(f[51], f[52], f[53]),
            placement,
            chain,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests;
