//! Height and water colliders a stage builds at runtime, as opposed to captured ones.

use crate::unity::{v3, Vec3};

/// An `AddToHeightMap` a stage created at runtime, rather than one a placed prefab carried.
///
/// The mesh stages build a `GameObject` per chunk, set `transform.position` and attach a collider
/// whose mesh is already **relative to that position** — so the world matrix is a pure translation
/// and no rotation or scale is involved. Kept as its own type rather than reusing [`super::Object`], which
/// is a capture record and carries the game's own answers for intermediates that do not exist here.
#[derive(Clone)]
pub struct Placed {
    pub(crate) name: &'static str,
    /// Which `ProceduralObject` the stage attached. They write different layers through different
    /// arithmetic, so this is not cosmetic — see `proc_objects::height` and `proc_objects::water`.
    pub(crate) kind: Kind,
    pub(crate) position: Vec3,
    pub(crate) vertices: Vec<Vec3>,
    pub(crate) indices: Vec<u32>,
    /// Prefabs `World.AddPrefab` had spawned when the stage built this chunk — its place among them
    /// in `WorldSetup.ProceduralObjects`. Set by the walk; see `stages::proc_objects::registration`.
    pub spawns_before: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// `AddToHeightMap` — road and rail mesh chunks.
    Height,
    /// `AddToWaterMap` — river mesh chunks, which also carry a `WaterBody` and so write topology.
    Water,
}

impl Placed {
    pub(crate) fn translated(
        name: &'static str,
        position: Vec3,
        vertices: Vec<Vec3>,
        indices: Vec<u32>,
    ) -> Placed {
        Placed { name, kind: Kind::Height, position, vertices, indices, spawns_before: 0 }
    }

    pub(crate) fn water(
        name: &'static str,
        position: Vec3,
        vertices: Vec<Vec3>,
        indices: Vec<u32>,
    ) -> Placed {
        Placed { name, kind: Kind::Water, position, vertices, indices, spawns_before: 0 }
    }

    /// Row-major `localToWorld` — a pure translation, as the stage's own `transform.position` is.
    pub(crate) fn local_to_world(&self) -> [[f32; 4]; 4] {
        [
            [1.0, 0.0, 0.0, self.position.x],
            [0.0, 1.0, 0.0, self.position.y],
            [0.0, 0.0, 1.0, self.position.z],
            [0.0, 0.0, 0.0, 1.0],
        ]
    }

    /// Its exact inverse — negated translation, no arithmetic to lose.
    pub(crate) fn world_to_local(&self) -> [[f32; 4]; 4] {
        [
            [1.0, 0.0, 0.0, -self.position.x],
            [0.0, 1.0, 0.0, -self.position.y],
            [0.0, 0.0, 1.0, -self.position.z],
            [0.0, 0.0, 0.0, 1.0],
        ]
    }

    /// The mesh-local AABB over the chunk's own vertices.
    ///
    /// **Not the template's box.** A generated chunk's `m_LocalAABB` is what
    /// `Mesh.RecalculateBounds` computes from the vertices it was just given — `IntegrateMainThread`
    /// calls exactly that — so here the vertex AABB *is* the stored one, and the caveat on
    /// [`super::actor_bounds`] about authored boxes does not apply.
    pub(crate) fn local_box(&self) -> Option<(Vec3, Vec3)> {
        let mut lo = v3(f32::INFINITY, f32::INFINITY, f32::INFINITY);
        let mut hi = v3(f32::NEG_INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
        for v in &self.vertices {
            lo = v3(lo.x.min(v.x), lo.y.min(v.y), lo.z.min(v.z));
            hi = v3(hi.x.max(v.x), hi.y.max(v.y), hi.z.max(v.z));
        }
        (!self.vertices.is_empty()).then_some((lo, hi))
    }
}
