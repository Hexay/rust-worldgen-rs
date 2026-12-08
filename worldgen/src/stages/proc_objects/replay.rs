//! `procobj-objects.bin` — every `AddToHeightMap` object one run cast, so the height half of
//! `ProcessProceduralObjects` can be re-run offline against the capture's own boundary.
//!
//! A trace-free `generate` takes minutes and gigabytes to reach the stage; the stage replay cannot
//! reach it at all, since it has neither the port's placements nor the mesh stages' chunks. Once
//! every stage before it is bit-exact, the game's `-in` snapshot IS the port's input, so these
//! objects plus that snapshot reproduce the stage exactly. Each spawned object also carries its
//! placement and prefab chain, so a pose or scale variant is recomputed offline rather than needing
//! another `generate`. Written under `MAPX_PROCOBJ_DUMP=<dir>`. The reader and its replay tests
//! were retired with the build-288 captures they read; recover them from git history.

use std::path::PathBuf;

use crate::formats::bake::height_maps::Level;
use crate::unity::physx::Object;
use crate::unity::quat::quat;
use crate::unity::{v3, Vec3};

/// Leads a file whose levels carry position too; `POD2` levels stop at scale, and a file with
/// neither header predates placements altogether.
const MAGIC: &[u8; 4] = b"POD3";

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
