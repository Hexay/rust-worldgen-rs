//! The per-prefab `AddToHeightMap` library — `MAPX_HEIGHT_MAPS`, from `prefabbake --write-heights`.
//!
//! `ProcessProceduralObjects` runs every `ProceduralObject` a placed prefab registered, and
//! `AddToHeightMap` is the one that writes the height layer. What it needs is per-prefab component
//! data the port cannot derive from its own state — a child GameObject's transform and the collider
//! beside it — so it is baked, exactly as the `EnvironmentVolume` and dungeon libraries are. The same
//! file carries the stage's other two families, `AddToWaterMap` ([`WaterObject`]) and
//! `AddToAlphaMap` ([`AlphaObject`]). The reader is [`read`].
//!
//! # What each half is for, and why both are needed
//!
//! - `local` composes with the spawn's placement to give the world matrix `Apply` queries through.
//! - `rotation`/`scale` are the SAME chain in the form PhysX is handed. Not redundant with `local`
//!   and not derivable from it: Unity fills the actor from `Transform.rotation`/`.lossyScale`, which
//!   accumulate up the hierarchy; rebuilding them by decomposing the composed matrix instead (the
//!   `skew+unity` variant in `physx::raycast`) loses raycast agreement.
//! - the collider's **AABB** gives `Collider.bounds`, which is the whole cell rectangle: it is the
//!   AABB of that box's eight corners through the world matrix, measured to one ulp against the
//!   capture — see [`crate::unity::physx::actor_bounds`], whose doc records the wrong spelling too.
//! - the collider's **triangles** are what the per-cell raycast runs against.
//!
//! The AABB is not derivable from the triangles. Unity stores `m_LocalAABB` on the mesh and it can be
//! authored wider than the geometry; on the captured objects the two differ by metres.
//!
//! # The gate, and the one that is absent
//!
//! `ProceduralObject.Awake` registers the object, and Unity does not call `Awake` on a component of
//! an inactive GameObject — so the bake collects only `activeInHierarchy` ones and there is no
//! second gate here. `AddToHeightMap` has no `enabled` check of its own: `Process` is called off the
//! `WorldSetup` list rather than by the component lifecycle, so a disabled behaviour still writes.

mod read;
pub(crate) use read::read_chain;
#[cfg(test)]
mod tests;

use std::collections::HashMap;

use crate::unity::matrix::Matrix4x4;
use crate::unity::quat::Quat;
use crate::unity::{v3, Vec3};

/// One mesh from the artefact's shared table.
///
/// Shared because 969 objects reference 44 meshes; the geometry is stored once and every collider
/// that uses it holds an index into [`Library::meshes`]. Inlining it per collider is a 67 MB file.
pub(crate) struct Mesh {
    /// `m_LocalAABB` as Unity stores it: centre and **half**-extent.
    pub(crate) center: Vec3,
    pub(crate) extent: Vec3,
    pub(crate) vertices: Vec<Vec3>,
    pub(crate) indices: Vec<u32>,
    /// PhysX's cooked hull, from `convex_hulls.json`; present for every mesh a convex collider uses.
    pub(crate) hull: Option<crate::unity::physx::convex::Hull>,
}

/// The shape `AddToHeightMap.Apply`'s `GetComponent<Collider>()` returns.
pub(crate) enum Collider {
    /// `m_Center` and `m_Size` in the collider's own local space, as authored.
    Box { center: Vec3, size: Vec3 },
    /// An index into [`Library::meshes`], not the geometry — see [`Mesh`].
    Mesh(usize),
    /// A `MeshCollider` with `m_Convex`: same index, but PhysX raycasts the cooked hull's planes and
    /// bounds it tightly — see [`crate::unity::physx::convex`]. The mesh's `hull` is always present.
    Convex(usize),
    /// A `MeshCollider` whose `m_Mesh` is null — 26 of the 969 objects, e.g. `powerplant_1`'s
    /// `sewer_drainwall_corner_1200x1200`.
    ///
    /// **Kept, not dropped.** Unity builds no PhysX shape for one, so `Collider.Raycast` can never
    /// return true and the object writes nothing; carrying it means the object count matches the
    /// bake and a future capture can confirm that rather than finding 26 objects missing with no
    /// record of why.
    Empty,
}

impl Library {
    /// Refuses a convex collider whose mesh has no cooked hull: the triangle cast is wrong for one,
    /// and quietly falling back to it would be a residual with no name on it.
    fn require_hulls(&self, path: &std::path::Path) -> Result<(), String> {
        // TODO: a convex AddToHeightMap needs the hull threaded through `height::cast_rays`; no bake has one.
        if let Some(object) = self.objects.values().flatten().find(|o| matches!(o.collider, Collider::Convex(_))) {
            return Err(format!("{}: {} is a convex AddToHeightMap, which is not ported", path.display(), object.name));
        }
        let colliders = self.objects.values().flatten().chain(self.waters.values().flatten().map(|w| &w.object));
        for object in colliders {
            if let Collider::Convex(at) = object.collider {
                if self.meshes[at].hull.is_none() {
                    return Err(format!(
                        "{}: {} has a convex collider and its mesh has no cooked hull — run `worldgen-lab cook-convex` (--features physx) on the bake",
                        path.display(),
                        object.name
                    ));
                }
            }
        }
        Ok(())
    }

    /// The collider's own local AABB as a `(min, max)` pair, whichever shape it is.
    pub(crate) fn local_box(&self, collider: &Collider) -> (Vec3, Vec3) {
        let (centre, half) = match collider {
            // A BoxCollider's `m_Size` is a full size, not a half-extent — the factor of two that
            // `ordered::Volume` documents for `Bounds`, in the other direction.
            Collider::Box { center, size } => {
                (*center, v3(size.x * 0.5, size.y * 0.5, size.z * 0.5))
            }
            Collider::Mesh(at) | Collider::Convex(at) => (self.meshes[*at].center, self.meshes[*at].extent),
            Collider::Empty => (v3(0.0, 0.0, 0.0), v3(0.0, 0.0, 0.0)),
        };
        (
            v3(centre.x - half.x, centre.y - half.y, centre.z - half.z),
            v3(centre.x + half.x, centre.y + half.y, centre.z + half.z),
        )
    }
}

pub(crate) struct Object {
    /// The GameObject's name, for diagnostics. The capture records `Add_To_Height` for every one of
    /// them, so it identifies the kind rather than the instance.
    pub(crate) name: String,
    /// Composed from the prefab root, so one placement completes it.
    pub(crate) local: Matrix4x4,
    /// The same chain as [`Self::local`], carried as the pose PhysX is handed rather than as the
    /// matrix. `Transform.rotation` and `.lossyScale` accumulate up the hierarchy; they are not a
    /// decomposition of the composed matrix, and using one costs 20 points of raycast agreement —
    /// see `physx::raycast`'s `skew` against `skew+unity`.
    ///
    /// `position` is the chain accumulated the same way, `parent.position + parent.rotation *
    /// Scale(parent.lossyScale, localPosition)` per level, NOT the composed matrix's translation
    /// column. The two agree in exact arithmetic; at a 190 m world coordinate they differ by a few
    /// ulps, which is 1e-5 m of hit point.
    pub(crate) position: Vec3,
    pub(crate) rotation: Quat,
    pub(crate) scale: Vec3,
    /// Each level below the prefab root, top-down; empty from a bake that predates it, which falls
    /// back to the pre-composed `rotation`/`scale`/`position` as one level.
    pub(crate) chain: Vec<Level>,
    pub(crate) collider: Collider,
    /// Registration order within the prefab, shared by height and water objects; `None` from a bake
    /// that predates it. See `stages::proc_objects::registration`.
    pub(crate) order: Option<u32>,
}

/// One `Transform` in a hierarchy: its LOCAL rotation, scale and position.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Level {
    pub(crate) rotation: Quat,
    pub(crate) scale: Vec3,
    pub(crate) position: Vec3,
}

impl Object {
    /// Top-down levels below the root; see [`Self::chain`].
    pub(crate) fn levels(&self) -> Vec<Level> {
        if self.chain.is_empty() {
            vec![Level { rotation: self.rotation, scale: self.scale, position: self.position }]
        } else {
            self.chain.clone()
        }
    }
}

/// `Transform.rotation` of the leaf under `root`: `((root·r1)·r2)·…` in the engine's per-operation
/// f32, level by level, since f32 does not reassociate.
pub(crate) fn world_rotation(root: Level, levels: &[Level]) -> Quat {
    levels.iter().fold(root.rotation, |acc, l| acc.mul_native(l.rotation))
}

/// `Transform.lossyScale` of the leaf — [`crate::unity::lossyscale`], which also picks PhysX's unit-scale
/// raycast path, since `isIdentity()` compares bits.
pub(crate) fn lossy_scale(root: Level, levels: &[Level]) -> Vec3 {
    crate::unity::lossyscale::lossy_scale(std::iter::once(root).chain(levels.iter().copied()).map(|l| (l.rotation, l.scale)))
}

/// `Transform.position` of the leaf: its local position carried up through every ancestor, child
/// upward, by [`Quat::transform_point_native`] — the engine's walk, not a matrix's translation.
pub(crate) fn world_position(root: Level, levels: &[Level]) -> Vec3 {
    let Some((leaf, parents)) = levels.split_last() else { return root.position };
    std::iter::once(&root)
        .chain(parents)
        .rev()
        .fold(leaf.position, |p, parent| parent.rotation.transform_point_native(parent.position, parent.scale, p))
}

/// One `AddToAlphaMap` — the other `ProceduralObject` that reaches the `.map`.
///
/// No collider: `Process` builds an OBB from the GameObject's world transform and the component's
/// own `bounds`, and zeroes every alpha cell under it.
pub(crate) struct AlphaObject {
    pub(crate) name: String,
    pub(crate) local: Matrix4x4,
    pub(crate) center: Vec3,
    /// `Bounds.size`, already doubled from the serialized `m_Extent` by the bake.
    pub(crate) size: Vec3,
}

/// One `AddToWaterMap` — the same pose and collider as an [`Object`], plus what `Process` reads off
/// its own component and its `WaterBody`. See `stages::proc_objects::water`.
pub(crate) struct WaterObject {
    pub(crate) object: Object,
    /// `automaticallyAddTerrainTopology`.
    pub(crate) auto_topology: bool,
    /// The raw `WaterBodyType` of `GetComponent<WaterBody>()`, `None` when there is none.
    pub(crate) body: Option<i32>,
}

pub(crate) struct Library {
    objects: HashMap<String, Vec<Object>>,
    waters: HashMap<String, Vec<WaterObject>>,
    alphas: HashMap<String, Vec<AlphaObject>>,
    pub(crate) meshes: Vec<Mesh>,
}

impl Library {
    /// A library built in memory, for designed-input tests.
    #[cfg(test)]
    pub(crate) fn from_parts(
        objects: HashMap<String, Vec<Object>>,
        waters: HashMap<String, Vec<WaterObject>>,
        meshes: Vec<Mesh>,
    ) -> Library {
        Library { objects, waters, alphas: HashMap::new(), meshes }
    }

    pub(crate) fn alpha_objects(&self, prefab: &str) -> &[AlphaObject] {
        self.alphas.get(&prefab.to_ascii_lowercase()).map(Vec::as_slice).unwrap_or(&[])
    }

    pub(crate) fn water_objects(&self, prefab: &str) -> &[WaterObject] {
        self.waters.get(&prefab.to_ascii_lowercase()).map(Vec::as_slice).unwrap_or(&[])
    }

    pub(crate) fn total_water(&self) -> usize {
        self.waters.values().map(Vec::len).sum()
    }

    /// Keyed on the asset path lowercased, the spelling `assetrules`' `FindPrefabNames` uses — the
    /// bake's key is the scene root's `m_Name`, which is that path as authored.
    pub(crate) fn objects(&self, prefab: &str) -> &[Object] {
        self.objects.get(&prefab.to_ascii_lowercase()).map(Vec::as_slice).unwrap_or(&[])
    }

    pub(crate) fn prefabs(&self) -> usize {
        self.objects.len()
    }

    #[cfg(test)]
    pub(crate) fn total(&self) -> usize {
        self.objects.values().map(Vec::len).sum()
    }
}
