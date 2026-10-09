//! PhysX colliders as `ProcessProceduralObjects` @173 queries them: the collider record, its actor
//! AABB, convex cooking and the ray-triangle cast. The capture files that score these are read by
//! `oracle::procobj_reader`.

pub mod convex;
mod placed;
pub(crate) mod raycast;

pub use placed::{Kind, Placed};

use crate::unity::quat::Quat;
use crate::unity::{v3, Vec3};

/// One `AddToHeightMap` object's collider, as the game held it.
#[derive(Debug, Clone)]
pub(crate) struct Object {
    pub(crate) index: i32,
    pub(crate) name: String,
    #[cfg_attr(not(test), allow(dead_code))] // read only by the capture tests
    pub(crate) collider: Collider,
    /// Diagnostics only. **Do not compose a matrix from these.** `rotation` and `scale` are
    /// `Transform.rotation` and `Transform.lossyScale`, decompositions of the world matrix rather
    /// than the transform's inputs — the captured decor rocks show an authored `0.9` reading back as
    /// `(0.9000000357627869, 0.8999999761581421, 0.9000000357627869)`. Use [`Self::world_to_local`]
    /// and [`Self::local_to_world`], which Unity composed and PhysX queried against; see
    /// [`crate::formats::placementmatrix`].
    pub(crate) position: Vec3,
    pub(crate) rotation: Quat,
    pub(crate) scale: Vec3,
    /// The exact `localScale` product from `procobj-scales.bin`, when the capture carries one.
    /// `None` for older captures; see `oracle::procobj_reader::attach_scales`.
    #[cfg_attr(not(test), allow(dead_code))] // read only by the capture tests
    pub(crate) exact_scale: Option<Vec3>,
    /// Row-major `m[row][col]`, as `Transform.localToWorldMatrix` / `worldToLocalMatrix`.
    pub(crate) local_to_world: [[f32; 4]; 4],
    pub(crate) world_to_local: [[f32; 4]; 4],
    /// `Collider.bounds` — PhysX's actor AABB, **not** an AABB over the transformed vertices. The
    /// whole of `Apply`'s cell loop range comes off this. Derivable — see [`actor_bounds`].
    ///
    /// A port needs `m_LocalAABB` and the placement, not a vertex buffer, to walk the same
    /// rectangle. The one thing left to watch is a bound landing exactly on a cell boundary, where a
    /// 1.5e-5 m error could still move an `Index` by one.
    pub(crate) bounds: (Vec3, Vec3),
    /// `Collider.bounds.size`, every ray's max distance — see [`crate::unity::gjk::Bounds::size`].
    pub(crate) bounds_size: Vec3,
    /// Mesh-local, exactly as `sharedMesh` held them. Empty for a non-mesh collider.
    pub(crate) vertices: Vec<Vec3>,
    pub(crate) indices: Vec<u32>,
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub(crate) enum Collider {
    Mesh,
    Box,
    Other,
}

impl Object {
    /// The mesh-local AABB, rebuilt from the dumped vertices.
    ///
    /// The port reads Unity's stored `m_LocalAABB` instead; this exists so the capture can score
    /// [`actor_bounds`] without one, and the ~1 ulp it costs is the difference between the two.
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

/// `Collider.bounds` — PhysX's actor AABB for a mesh collider, which `AddToHeightMap.Apply` takes
/// its whole cell rectangle from.
///
/// The **eight corners of the local AABB** through `local_to_world`, not an AABB over the
/// transformed vertices. Worst measured error is one ulp at a 200 m coordinate (from rebuilding the
/// local box from vertices instead of `m_LocalAABB`); the vertex spelling is metres too small and reads exact in `y` for a yaw-only object,
/// which is what makes it a convincing wrong answer.
#[cfg(test)]
pub(crate) fn actor_bounds(local_to_world: &[[f32; 4]; 4], lo: Vec3, hi: Vec3) -> (Vec3, Vec3) {
    let mut min = v3(f32::INFINITY, f32::INFINITY, f32::INFINITY);
    let mut max = v3(f32::NEG_INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
    for corner in 0..8 {
        let local = v3(
            if corner & 1 == 0 { lo.x } else { hi.x },
            if corner & 2 == 0 { lo.y } else { hi.y },
            if corner & 4 == 0 { lo.z } else { hi.z },
        );
        let world = raycast::multiply_point(local_to_world, local);
        min = v3(min.x.min(world.x), min.y.min(world.y), min.z.min(world.z));
        max = v3(max.x.max(world.x), max.y.max(world.y), max.z.max(world.z));
    }
    (min, max)
}
