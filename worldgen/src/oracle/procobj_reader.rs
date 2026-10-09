//! `procobj-meshes.bin` and `procobj-hits.bin` — the oracle for `ProcessProceduralObjects` @173.
//!
//! `AddToHeightMap.Apply` walks a cell rectangle and samples a `MeshCollider` with a straight-down
//! PhysX raycast, so porting the stage needs three separate things to be right: the mesh
//! `PathList.CreateMesh` built, the raycast against it, and the map write. A layer diff scores only
//! their composition, and would blame whichever of the three the reader happened to suspect.
//!
//! These two files are recorded together per object — the collider's own mesh AND the per-cell hit
//! results — which splits that into three independent questions:
//!
//! 1. does the port's generated mesh match [`crate::unity::physx::Object::vertices`]?  (`PathMeshTemplate::Generate`)
//! 2. does the port's raycast over *those* vertices match [`Hits::cells`]?  (PhysX ray-triangle)
//! 3. does the port's map write over *those* hits match the layer snapshot?  (`Apply` itself)
//!
//! Question 2 is the one that needs an oracle rather than a transcription: PhysX is native and,
//! unlike `UnityPlayer.dll`'s `Matrix4x4` members, is not reachable through Mono's InternalCall name
//! table — see docs/spec/NATIVE-READING.md for what that recipe does and does not cover.
//!
//! **Water is not in these files.** `AddToWaterMap` raycasts from a different origin over a
//! different distance, skips the raycast for an axis-aligned `BoxCollider`, and computes two of its
//! four loop bounds with mixed axes. `probe/ProceduralObjectTrace.cs` says what a water half has to
//! mirror; until it exists, a port of the water path is untested rather than wrong.

mod attach;
mod read;

pub(crate) use attach::pair;
#[cfg(test)]
pub(crate) use attach::attach_scales;
pub(crate) use read::{read_hits, read_objects, read_origins};
#[cfg(test)]
pub(crate) use read::{read_scales, read_transforms};

#[cfg(test)]
use crate::unity::quat::Quat;
use crate::unity::{v3, Vec3};

/// One object's cell rectangle and what the raycast returned for each cell.
#[derive(Debug)]
pub(crate) struct Hits {
    pub(crate) index: i32,
    /// Inclusive, as `Apply`'s `for` bounds are.
    pub(crate) x: (i32, i32),
    pub(crate) z: (i32, i32),
    /// In `Apply`'s own order: z outer, x inner. `None` is a miss, where the game substitutes 0 and
    /// then skips the cell entirely — a miss is not a zero height.
    pub(crate) cells: Vec<Option<f32>>,
}

impl Hits {
    pub(crate) fn expected_cells(&self) -> usize {
        ((self.x.1 - self.x.0 + 1) as usize) * ((self.z.1 - self.z.0 + 1) as usize)
    }
}

/// One object's `Transform.localScale` chain, nearest first, from `procobj-scales.bin`.
///
/// The transform's own inputs, where [`crate::unity::physx::Object::scale`] is a decomposition of the world matrix. The
/// world scale PhysX cooks with is the product up the chain; the multiply is left to the caller
/// because the order of it is exactly what an ulp can turn on.
#[cfg(test)]
#[derive(Debug)]
pub(crate) struct Scales {
    pub(crate) index: i32,
    /// `[0]` is the object's own `localScale`; the last is the root's.
    pub(crate) chain: Vec<Vec3>,
}

#[cfg(test)]
impl Scales {
    /// The chain multiplied root-first, which is the order Unity composes ancestor matrices in.
    pub(crate) fn world(&self) -> Vec3 {
        self.chain.iter().rev().fold(v3(1.0, 1.0, 1.0), |a, s| v3(a.x * s.x, a.y * s.y, a.z * s.z))
    }
}

/// The world-space origins `AddToHeightMap.Apply` actually cast from, per object.
///
/// Separable, so it is two axis arrays rather than one origin per cell. The port can rebuild these
/// from `DenormalizeX(Coordinate(j))`, and that is exactly the problem: at size 1000 they are near
/// 500, where an f32 ulp is 6.1e-5, and the world-to-vertex transform cancels two such numbers.
#[derive(Debug)]
pub(crate) struct Origins {
    #[cfg_attr(not(test), allow(dead_code))] // read only by the capture tests
    pub(crate) index: i32,
    pub(crate) x: (i32, i32),
    pub(crate) z: (i32, i32),
    /// `bounds.max.y`, the height every ray starts from.
    pub(crate) top: f32,
    /// `bounds.size.y`, the ray's max distance.
    pub(crate) height: f32,
    /// `DenormalizeX(Coordinate(j))` for `j` in `x.0..=x.1`.
    pub(crate) world_x: Vec<f32>,
    /// `DenormalizeZ(Coordinate(i))` for `i` in `z.0..=z.1`.
    pub(crate) world_z: Vec<f32>,
}

impl Origins {
    /// The origin for a cell, by the same indices `Hits` is walked with.
    pub(crate) fn at(&self, x: i32, z: i32) -> Vec3 {
        v3(self.world_x[(x - self.x.0) as usize], self.top, self.world_z[(z - self.z.0) as usize])
    }
}

/// One object's full transform chain and the competing world-pose spellings, from
/// `procobj-transforms.bin`.
///
/// **Unity exposes no API for PhysX's `PxTransform` or `PxMeshScale`**, so no capture can record
/// them directly. This records every Unity-side value PhysX could have been handed instead:
/// `Transform` stores local TRS and
/// derives the world rotation on demand, while `Matrix4x4.rotation` derives it from the composed
/// matrix by another route, and the two need not agree to the bit.
#[cfg(test)]
#[allow(dead_code)] // the record's full layout; the lossyscale tests read only the chain and rotation
#[derive(Debug)]
pub(crate) struct Transforms {
    pub(crate) index: i32,
    /// Nearest first, root last.
    pub(crate) chain: Vec<Level>,
    /// `Transform.position` / `Transform.rotation` — what the mesh record already carries.
    pub(crate) position: Vec3,
    pub(crate) rotation: Quat,
    /// The same pose taken off `localToWorldMatrix` instead. A different rounding of the same thing.
    pub(crate) matrix_position: Vec3,
    pub(crate) matrix_rotation: Quat,
    pub(crate) matrix_lossy_scale: Vec3,
}

#[cfg(test)]
#[allow(dead_code)] // the record's full layout, as for `Transforms`
#[derive(Debug)]
pub(crate) struct Level {
    pub(crate) local_position: Vec3,
    pub(crate) local_rotation: Quat,
    pub(crate) local_scale: Vec3,
    pub(crate) local_to_world: [[f32; 4]; 4],
}

#[cfg(test)]
mod tests;
