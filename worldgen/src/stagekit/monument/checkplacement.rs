//! `MonumentInfo.CheckPlacement` — three of the box's four ground corners must sit on topology the
//! monument's tier allows. See docs/spec/PLACEMENT-SPEC.md §3.
//!
//! Managed C#. The corner arithmetic rounds per component at the `Vector3` field stores, which is
//! [`crate::unity::gjk::Obb::get_point`]; everything else here is integer.

use crate::unity::gjk::{Bounds, Obb};
use crate::unity::quat::Quat;
use crate::terrain::sample::Sampler;
use crate::unity::Vec3;

/// `MonumentInfo.TierToMask`. `Tier` defaults to `(MonumentTier)(-1)`, so the mask is normally all
/// three tiers — but a prefab dumped with `Tier == 0` masks to zero and can *never* place, which is
/// worth checking before hunting for a bug elsewhere.
pub(crate) fn tier_to_mask(tier: i32) -> i32 {
    let mut num = 0;
    if tier & 1 != 0 {
        num |= 0x400_0000;
    }
    if tier & 2 != 0 {
        num |= 0x800_0000;
    }
    if tier & 4 != 0 {
        num |= 0x1000_0000;
    }
    num
}

/// The `WaterBody` child the water branch reads, as captured per prefab. `MinWaterLevel` reads
/// `Collider.bounds`, which only means anything in a live scene, so it is dumped rather than
/// reproduced — and for a prefab with no lake water body the branch is a constant pass.
#[derive(Clone, Copy, Debug, Default)]
pub struct LakeWaterBody {
    pub min_water_level: f32,
}

/// `MonumentInfo.TierToMaskWithNeighbours` — the mask a candidate gets when `allowAdjacentTier`
/// is set, which widens the accepted tier by one step in each direction before masking.
/// Only `PlacementRungs` ever sets that flag.
pub(crate) fn tier_to_mask_with_neighbours(tier: i32) -> i32 {
    let num = tier & 7;
    tier_to_mask((num | (num << 1) | (num >> 1)) & 7)
}

/// `CheckPlacement(pos, rot, scale)` — the two optional parameters at their C# defaults: 3 corners,
/// no adjacent tier.
pub(crate) fn check_placement(
    sampler: &Sampler,
    bounds: Bounds,
    tier: i32,
    lake: Option<LakeWaterBody>,
    pos: Vec3,
    rot: Quat,
    scale: Vec3,
) -> bool {
    check_placement_with(sampler, bounds, tier, lake, pos, rot, scale, 3, false)
}

/// The corner test's working, kept so a `CheckPlacement` disagreement can be read as "two corners
/// of four, and here is the topology at each" rather than as a bare false. `check_placement_with`
/// is the only consumer that matters; `worldgen-lab replay` prints it when an acceptance flips.
pub struct Corners {
    pub topology: [i32; 4],
    pub mask: i32,
    pub matched: i32,
}

/// The four ground corners of the placed OBB, their topology, and how many the tier mask accepts.
#[allow(clippy::too_many_arguments)]
pub fn corner_topology(
    sampler: &Sampler,
    bounds: Bounds,
    tier: i32,
    pos: Vec3,
    rot: Quat,
    scale: Vec3,
    allow_adjacent_tier: bool,
) -> Corners {
    let obb = Obb::new(pos, scale, rot, bounds);
    // y is 0, which kills the `up` term exactly; note 2 and 3 are the diagonal pair, not adjacent.
    let topology = [
        sampler.get_topology(obb.get_point(-1.0, 0.0, -1.0)),
        sampler.get_topology(obb.get_point(-1.0, 0.0, 1.0)),
        sampler.get_topology(obb.get_point(1.0, 0.0, -1.0)),
        sampler.get_topology(obb.get_point(1.0, 0.0, 1.0)),
    ];
    let mask = if allow_adjacent_tier {
        tier_to_mask_with_neighbours(tier)
    } else {
        tier_to_mask(tier)
    };
    let matched = topology.iter().filter(|t| mask & **t != 0).count() as i32;
    Corners { topology, mask, matched }
}

/// `CheckPlacement(pos, rot, scale, minCorners, allowAdjacentTier)`.
///
/// The two trailing parameters are C# optionals that only the 287 build ever passes: `Process`
/// calls it through `PlacementRungs[0]` (3, false) and `PlaceRemainingMonuments` walks all nine
/// rungs, relaxing to 2 then 1 corners and finally allowing an adjacent tier.
#[allow(clippy::too_many_arguments)]
pub(crate) fn check_placement_with(
    sampler: &Sampler,
    bounds: Bounds,
    tier: i32,
    lake: Option<LakeWaterBody>,
    pos: Vec3,
    rot: Quat,
    scale: Vec3,
    min_corners: i32,
    allow_adjacent_tier: bool,
) -> bool {
    let corners = corner_topology(sampler, bounds, tier, pos, rot, scale, allow_adjacent_tier);
    if corners.matched < min_corners {
        return false;
    }
    match lake {
        // Negated rather than `>=`: the C# is `if (sum < 1f) return false`, and a NaN sum fails the
        // `<` and so places. `>=` would reject it instead.
        #[allow(clippy::neg_cmp_op_on_partial_ord)]
        Some(lake) => !((pos.y as f64 + lake.min_water_level as f64) < 1.0),
        None => true,
    }
}

#[cfg(test)]
mod tests;
