//! `PlaceMonuments.GetDistanceInfo` — how far a candidate sits from everything already placed.
//!
//! Managed C#, so [`crate::unity`]'s narrowing rules apply to the arithmetic here; the distances
//! themselves come from [`crate::unity::gjk`], which is not. See docs/spec/PLACEMENT-SPEC.md §2.
//!
//! Two things a reader will want to reassociate and must not. **Operand order**: the placed
//! monument is always the receiver and the candidate the argument, and `GJK.Distance2` is not
//! bit-symmetric. **Two constructors**: a placed monument's box comes from the scaleless
//! [`Obb::unscaled`], the candidate's from the four-argument [`Obb::new`].
//!
//! The three `max*` fields are computed by the game and never read by `Process`, so they are
//! omitted; [`DistanceInfo`] says why and what has to happen if one is ever needed.

use crate::unity::gjk::{Bounds, Obb};
use crate::unity::quat::Quat;
use crate::unity::{self, Vec3};

mod reject;
mod roadside_info;

pub(crate) use reject::Reject;
pub(crate) use roadside_info::{roadside_among, roadside_fixed, RoadsideFixed};

/// One monument accepted earlier in this same attempt — `PlaceMonuments.SpawnInfo`.
#[derive(Clone, Debug)]
pub struct Spawn {
    /// `Path.GetDirectoryName(name)`, compared ordinally: same-type means same *folder*, not same
    /// prefab. The trace dumps carry Windows separators.
    pub(crate) folder: String,
    pub position: Vec3,
    pub(crate) rotation: Quat,
    pub(crate) scale: Vec3,
    pub(crate) dungeon_entrance: bool,
    pub(crate) dungeon_entrance_pos: Vec3,
    /// [`Obb::new`] of the transform above. A spawn never moves once accepted and every later
    /// candidate measures against it, so the box is built once here rather than per pair.
    obb: Obb,
    /// The box's bounding-sphere radius, `sqrt(obb.reject)`.
    radius: f32,
}

impl Spawn {
    pub(crate) fn new(
        folder: String,
        position: Vec3,
        rotation: Quat,
        scale: Vec3,
        bounds: Bounds,
        dungeon_entrance: Option<Vec3>,
    ) -> Spawn {
        let obb = Obb::new(position, scale, rotation, bounds);
        Spawn {
            folder,
            position,
            rotation,
            scale,
            dungeon_entrance: dungeon_entrance.is_some(),
            dungeon_entrance_pos: dungeon_entrance.unwrap_or_default(),
            obb,
            radius: unity::sqrt(obb.reject),
        }
    }
}

/// `TerrainMeta.Path.Monuments` and `Path.DungeonGridEntrances` — cross-stage state, accumulated by
/// every earlier `PlaceMonuments` instance. Per-stage RNG independence does not extend to this, so
/// it is a required input snapshot rather than something the stage can rebuild.
#[derive(Clone, Debug, Default)]
pub struct Placed {
    /// `MonumentInfo.obbBounds`, already in world space.
    pub monuments: Vec<Obb>,
    /// `DungeonGridInfo` positions; the distance to one is a plain squared magnitude.
    pub dungeon_entrances: Vec<Vec3>,
    /// The prefab asset path of each entry of `monuments`, in the same order.
    ///
    /// Filled by both producers because only they know the iteration rule — `landmarks::read` takes
    /// every entry, `derived_placed` skips a spawn it cannot resolve — and recovering the alignment
    /// afterwards would mean duplicating that rule where it could drift. Empty on the paths that
    /// never needed it.
    pub(crate) names: Vec<String>,
    /// `MonumentInfo.HasDungeonLink` and `WantsDungeonLink` per entry of `monuments`.
    ///
    /// Empty unless a caller supplied them, and **only [`roadside_fixed`] reads them** — `PlaceMonuments`
    /// partitions on `Folder` and never asks. Kept parallel rather than folded into `monuments` so
    /// that it cannot change any scored `PlaceMonuments` row.
    pub(crate) links: Vec<Link>,
    /// See [`Placed::radii`].
    radii: std::sync::OnceLock<Vec<f32>>,
}

/// The two `MonumentInfo` flags `PlaceMonumentsRoadside.GetDistanceInfo` partitions on.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Link {
    pub(crate) has: bool,
    pub(crate) wants: bool,
}

/// `GetDistanceInfo`'s result, **minus the three `max*` fields the game also computes**.
///
/// Nothing reads them — `score::score` and `too_close_at` take only the minima. A maximum needs
/// every pair evaluated, so carrying them would make the lower-bound prune in
/// [`get_distance_info`] impossible. If a future gate needs a maximum, it has to come back *with* the prune removed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct DistanceInfo {
    pub(crate) min_same_type: f32,
    pub(crate) min_different_type: f32,
    pub(crate) min_dungeon_entrance: f32,
}

impl Default for DistanceInfo {
    fn default() -> Self {
        DistanceInfo {
            min_same_type: f32::MAX,
            min_different_type: f32::MAX,
            min_dungeon_entrance: f32::MAX,
        }
    }
}

/// How far under a bound the prune declines to trust it — see [`CENTRE_MARGIN`], same argument.
const BOUND_MARGIN: f32 = 0.99;

/// A true lower bound on the distance between two OBBs, from their bounding spheres.
///
/// `distance(A, B) >= |cA - cB| - rA - rB`, and both boxes are contained in those spheres. Built
/// from [`Spawn::centre`] and the unrotated extents rather than from an `Obb`, which is the point:
/// the pruned path costs one quaternion rotation where `Obb::new` costs four and the GJK walk
/// costs far more.
fn sphere_gap(centre_a: Vec3, radius_a: f32, centre_b: Vec3, radius_b: f32) -> f32 {
    let gap = unity::sqrt((centre_a - centre_b).sqr_magnitude()) - radius_a - radius_b;
    let gap = gap.max(0.0) * BOUND_MARGIN;
    gap * gap
}

/// Argument list mirrors `GetDistanceInfo`'s; grouping them would hide which of the game's
/// parameters is which.
#[allow(clippy::too_many_arguments)]
pub(crate) fn get_distance_info(
    spawns: &[Spawn],
    placed: &Placed,
    folder: &str,
    bounds: Bounds,
    monument_pos: Vec3,
    monument_rot: Quat,
    monument_scale: Vec3,
    dungeon_pos: Vec3,
    reject: Reject,
) -> Option<DistanceInfo> {
    let mut result = DistanceInfo::default();
    let obb = Obb::new(monument_pos, monument_scale, monument_rot, bounds);
    if reject.proven_by_centres(spawns, placed, folder, obb.position, dungeon_pos) {
        return None;
    }

    // Only the minimum survives, so a pair whose lower bound already clears the running minimum
    // cannot change the answer and is skipped. Exact: the bound is true geometry and the update is
    // a strict `<`, so a skipped pair was never going to be taken.
    let obb_radius = unity::sqrt(obb.reject);
    for spawn in spawns {
        let min = if spawn.folder == folder {
            &mut result.min_same_type
        } else {
            &mut result.min_different_type
        };
        if sphere_gap(obb.position, obb_radius, spawn.obb.position, spawn.radius) >= *min {
            continue;
        }
        let num = spawn.obb.sqr_distance(&obb);
        if num < *min {
            *min = num;
            // One distance under the threshold is already the reject: the final minimum can only
            // be smaller, and it is rooted with this same `sqrt`. Same exit as `proven_by_centres`.
            let threshold = if spawn.folder == folder { reject.same_type } else { reject.different_type };
            if unity::sqrt(num) < threshold {
                return None;
            }
        }
    }
    for spawn in spawns.iter().filter(|s| s.dungeon_entrance) {
        let sqr_magnitude = (spawn.dungeon_entrance_pos - dungeon_pos).sqr_magnitude();
        if sqr_magnitude < result.min_dungeon_entrance {
            result.min_dungeon_entrance = sqr_magnitude;
        }
    }

    for (monument, radius) in placed.monuments.iter().zip(placed.radii()) {
        // Same prune. These are already `Obb`s, so only the GJK walk is saved, not a construction.
        if sphere_gap(obb.position, obb_radius, monument.position, *radius)
            >= result.min_different_type
        {
            continue;
        }
        let num2 = monument.sqr_distance(&obb);
        if num2 < result.min_different_type {
            result.min_different_type = num2;
            if unity::sqrt(num2) < reject.different_type {
                return None;
            }
        }
    }
    for entrance in &placed.dungeon_entrances {
        let num3 = (*entrance - dungeon_pos).sqr_magnitude();
        if num3 < result.min_dungeon_entrance {
            result.min_dungeon_entrance = num3;
        }
    }

    // The sentinels survive on exact `!=`, so an empty world leaves `float.MaxValue` in place and
    // the caller's `minSame < MinDistanceSameType` is false — i.e. it passes.
    let root = |value: f32, sentinel: f32| {
        if value != sentinel {
            unity::sqrt(value)
        } else {
            value
        }
    };
    Some(DistanceInfo {
        min_same_type: root(result.min_same_type, f32::MAX),
        min_different_type: root(result.min_different_type, f32::MAX),
        min_dungeon_entrance: root(result.min_dungeon_entrance, f32::MAX),
    })
}

impl Placed {
    /// Each monument's bounding-sphere radius, `sqrt(reject)`, rooted on first use.
    ///
    /// Gotcha: `monuments` must be complete before the first candidate is measured — it is `pub`,
    /// and a push after this would leave the zip in the callers short.
    pub(crate) fn radii(&self) -> &[f32] {
        let radii = self.radii.get_or_init(|| self.monuments.iter().map(|m| unity::sqrt(m.reject)).collect());
        assert_eq!(radii.len(), self.monuments.len(), "a monument was placed after the first measure");
        radii
    }

    /// Whether every placed monument carries its dungeon-link flags — [`roadside_fixed`]'s precondition.
    pub(crate) fn links_complete(&self) -> bool {
        self.links.len() == self.monuments.len()
    }
}
