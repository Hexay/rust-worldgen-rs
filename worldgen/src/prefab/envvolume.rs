//! `EnvironmentManager.Check(OBB, EnvironmentType)` — the gate behind `GenerateDungeonGrid` @49,
//! `PlaceCliffs` @109 and `PlaceDecorUniform` "Cliffs Jutting" @117.
//!
//! ```text
//! Prefab.ApplyEnvironmentVolumeChecks(pos, rot, scale)   // one OBB per EnvironmentVolumeCheck
//!   -> EnvironmentVolumeCheck.Check(obb) => !EnvironmentManager.Check(obb, Type)
//!   -> Physics.OverlapBoxNonAlloc(obb.position, obb.extents, buf, obb.rotation, 262144, Collide)
//!   -> any hit whose GameObject carries an EnvironmentVolume with (Type & type) != 0
//! ```
//!
//! `GamePhysics.HandleIgnoreCollision(pos, 262144)` is a no-op for this mask: it clears bit 23
//! (terrain) and bit 4 (water) only, and 262144 is bit 18 alone. So the query is exactly layer 18,
//! triggers included, and the trigger flag is always set — `EnvironmentVolume.UpdateTrigger` writes
//! `trigger.isTrigger = true` in `Awake`.
//!
//! **The queried shape is the collider, not `Center`/`Size`.** `UpdateTrigger` adopts whatever
//! `Collider` is already on the GameObject and only writes `Center`/`Size` into it when that
//! collider is a `BoxCollider`. Anything else keeps its authored shape and the component's fields
//! are dead data, which is why [`Collider`] below is a sum type and a non-box shape is an error
//! rather than an approximation.
//!
//! The volume set is derived state, not runtime-only: `World.AddPrefab` does
//! `if (!Cached) SpawnPrefab(...)`, so every prefab placed at an earlier order really is
//! instantiated with its colliders. `env_volumes.json` is that set, delta-encoded per sequence
//! point by `probe/EnvironmentVolumeDump.cs`; `env_volume_checks.json` is every call the game made
//! with the answer it gave, which is what turns [`Scene::check`] from an argument into a
//! measurement (BIT-EXACT-METHOD §3).
//!
//! Build note: `EnvironmentManager.Check` was rewritten between the older `rustserver` install and the
//! current steamcmd build — old is `(Get(obb) & type) != 0` over `GamePhysics.OverlapOBB`, new is a
//! direct `OverlapBoxNonAlloc` with an early return. Same query, same mask, same trigger
//! interaction; OR-then-mask and any-match agree on every input, so this port serves both.

use crate::unity::gjk::{Bounds, Obb};
use crate::unity::quat::Quat;
use crate::unity::obb::{intersects, to_bounds};
use crate::unity::Vec3;

pub(crate) mod bake;
mod dump;
mod grid;
mod parse;
mod prefab;

use grid::Grid;

pub use dump::{Check, Delta, Dump};
pub(crate) use prefab::{apply, check_volumes, read_checks, read_volumes, PrefabCheck, PrefabVolume};

/// `EnvironmentType`, from the current build. Dumped as `typeValue` so no flag-string parsing is
/// involved; the names are here because the check log is read by hand more often than by code.
pub(crate) const UNDERGROUND: i32 = 0x1;
pub(crate) const TRAIN_TUNNELS: i32 = 0x20;

/// PhysX only sees colliders on this layer. `262144 == 1 << 18`.
pub(crate) const LAYER: i32 = 18;

/// The collider PhysX actually queries. Only `Box` has an exact test: 73 of the 221 queryable
/// volumes at size 1000 are `MeshCollider`s (the underwater-lab modules), and box-vs-triangle-mesh
/// is a different primitive. Guessing one would silently turn a rejection into an acceptance — the
/// exact failure this module exists to remove — so an unsupported shape that survives the
/// broad-phase is reported as [`Answer::Undecided`] rather than answered.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Collider {
    Box { center: Vec3, size: Vec3 },
    Unsupported,
}

#[derive(Clone, Debug)]
pub struct Volume {
    pub(crate) name: String,
    pub(crate) type_flags: i32,
    pub(crate) position: Vec3,
    pub(crate) rotation: Quat,
    pub(crate) lossy_scale: Vec3,
    pub(crate) layer: i32,
    pub(crate) active: bool,
    pub(crate) collider: Collider,
    pub(crate) collider_kind: String,
    /// `Collider.bounds` — the world AABB PhysX's broad phase indexes, dumped rather than derived.
    /// An overlap requires the AABBs to overlap, so a rejection here is sound for *any* shape,
    /// which is what keeps the mesh volumes from making the whole answer unknown.
    ///
    /// `None` when the GameObject has no collider at all — 3,468 of the 3,872 volumes at size 1000,
    /// all of them inactive, because `EnvironmentVolume.UpdateTrigger` only adds one in `Awake`.
    /// No collider means no shape in the PhysX scene and so no possible hit.
    pub(crate) bounds: Option<(Vec3, Vec3)>,
}

impl Volume {
    /// The volume as an `OBB`, in the same spelling `OBB(Transform, Bounds)` uses — the transform's
    /// world position, rotation and `lossyScale` against the collider's local centre and size.
    /// `None` for any shape that is not a box.
    pub(crate) fn obb(&self) -> Option<Obb> {
        match self.collider {
            Collider::Box { center, size } => Some(Obb::new(
                self.position,
                self.lossy_scale,
                self.rotation,
                Bounds::from_size(center, size),
            )),
            Collider::Unsupported => None,
        }
    }

    /// Visible to `Physics.OverlapBoxNonAlloc(.., 262144, QueryTriggerInteraction.Collide)`.
    ///
    /// An inactive GameObject has no collider in the PhysX scene at all, so it cannot be hit; the
    /// layer test is the mask. `isTrigger` is deliberately *not* a filter — `Collide` is what the
    /// call passes and it means "hit triggers too".
    pub(crate) fn queryable(&self) -> bool {
        self.active && self.layer == LAYER
    }

    /// Broad phase. `min`/`max` of the dumped `Collider.bounds` against the query box's own AABB;
    /// touching counts, because PhysX treats contact as overlap.
    pub(crate) fn aabb_overlaps(&self, min: Vec3, max: Vec3) -> bool {
        let Some((center, extents)) = self.bounds else {
            return false;
        };
        let lo = center - extents;
        let hi = center + extents;
        lo.x <= max.x
            && hi.x >= min.x
            && lo.y <= max.y
            && hi.y >= min.y
            && lo.z <= max.z
            && hi.z >= min.z
    }
}

/// What [`Scene::check`] could establish.
///
/// `Undecided` is not a failure of the trace — it is a volume whose shape has no exact test here,
/// which the broad phase could not rule out. It must never be silently folded into `Miss`.
#[derive(Debug)]
pub(crate) enum Answer<'a> {
    Hit,
    Miss,
    Undecided(&'a Volume),
}

/// The scene's environment volumes at one sequence point.
#[derive(Clone, Debug, Default)]
pub struct Scene {
    pub volumes: Vec<Volume>,
    /// Broad phase for [`Scene::check`], built on the first query — see [`Grid`].
    ///
    /// Rebuilt whenever `volumes` has changed length, because that field is `pub` and both scene
    /// builders fill it by pushing *after* construction. A stale index would be a silently wrong
    /// gate, so the length it was built for is stored beside it rather than assumed.
    grid: std::cell::RefCell<Option<Grid>>,
}

impl Scene {
    /// `EnvironmentManager.Check` — true when any queryable volume of a matching type overlaps.
    ///
    /// Order-independent, unlike the game's early return, because the answer is a disjunction. The
    /// volume responsible is returned rather than a bare bool so a mismatch in the cross-check names
    /// a culprit instead of a percentage.
    ///
    /// A definite `Hit` outranks an undecided mesh: the disjunction is already true.
    pub(crate) fn check(&self, obb: &Obb, type_mask: i32) -> Answer<'_> {
        let (min, max) = to_bounds(obb);

        let mut cell = self.grid.borrow_mut();
        if cell.as_ref().is_none_or(|g| g.built_for != self.volumes.len()) {
            *cell = Some(Grid::build(&self.volumes));
        }
        let mut candidates = Vec::new();
        cell.as_ref().expect("just built").candidates(min, max, &mut candidates);
        drop(cell);

        let mut undecided = None;
        for volume in candidates.iter().map(|&i| &self.volumes[i as usize]) {
            if !volume.queryable() || volume.type_flags & type_mask == 0 {
                continue;
            }
            if !volume.aabb_overlaps(min, max) {
                continue;
            }
            match volume.obb() {
                Some(box_obb) => {
                    if intersects(obb, &box_obb) {
                        return Answer::Hit;
                    }
                }
                None => undecided = undecided.or(Some(volume)),
            }
        }
        match undecided {
            Some(volume) => Answer::Undecided(volume),
            None => Answer::Miss,
        }
    }
}
