//! The `PlaceMonuments` candidate score, and the two rejects that bracket it.
//!
//! Managed C# and integer at the top, but not safely so: `num9` is an `int` computed from two
//! `Mathf.RoundToInt` calls whose arguments are `sqrt(sqrDistance)` squared again. That round trip
//! is where a one-ulp difference in [`crate::unity::gjk`] becomes a different placement. See
//! docs/spec/PLACEMENT-SPEC.md §1.
//!
//! What this is *not* is "keep the best of 10 000 candidates". `num9 <= num7` is tested before any
//! gate runs, so the loop takes the first strictly-improving candidate that then passes — at most
//! 8 of them, and exactly one when `DistanceDifferentType` is `Any`, which is the default.

use crate::stagekit::monument::distanceinfo::DistanceInfo;
use crate::unity::round_to_int;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum DistanceMode {
    #[default]
    Any,
    Min,
    Max,
}

/// The scene-serialised fields of one `PlaceMonuments` instance that the score reads, from
/// `stages.json`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Settings {
    pub(crate) min_distance_same_type: i32,
    pub(crate) min_distance_different_type: i32,
    pub(crate) distance_same_type: DistanceMode,
    pub(crate) distance_different_type: DistanceMode,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            min_distance_same_type: 500,
            min_distance_different_type: 0,
            distance_same_type: DistanceMode::Max,
            distance_different_type: DistanceMode::Any,
        }
    }
}

/// `num5` — the priority base, from `num4`.
///
/// The game's fallback is asymmetric: `Parameters.Priority + 1` when the component exists, and
/// `PrefabPriority.Low` (= 1) when it does not, *not* `Default + 1` (= 3). `MonumentDump` already
/// applies that fallback, so `monuments.json`'s `priority` **is** `num4` and must not be
/// incremented again — doing so multiplies the base by up to 81. (docs/spec/PLACEMENT-SPEC.md §1 says the
/// field is raw; it is not. The dump is the authority here, and it is what this port reads.)
pub(crate) fn priority_base(num4: i32) -> i32 {
    100000 * num4 * num4 * num4 * num4
}

/// `PlaceMonuments.MinDistanceFloor`, the 50 m below which `RelaxDistance` refuses to relax.
pub(crate) const MIN_DISTANCE_FLOOR: i32 = 50;

/// `(int)PrefabPriority.Highest + 1`, expressed in the dump's already-incremented `priority`.
///
/// The 287 build tests `GetPriority(prefab) >= PrefabPriority.Highest` on the *raw* enum
/// (`Lowest=0 … Highest=4`), while `monuments.json`'s `priority` is that value already plus one —
/// see [`priority_base`]. So the same predicate is `priority >= 5` here.
pub(crate) const REQUIRED_PRIORITY: i32 = 5;

/// `PlaceMonuments.RelaxDistance` — 287 only.
///
/// A configured distance at or below the 50 m floor is never relaxed; above it the relaxed value is
/// clamped back up to the floor. `Mathf.Max` over `float`, so the multiply narrows at the argument.
pub(crate) fn relax_distance(configured: i32, relaxation: f32) -> f32 {
    if configured <= MIN_DISTANCE_FLOOR {
        return configured as f32;
    }
    (configured as f32 * relaxation).max(MIN_DISTANCE_FLOOR as f32)
}

/// The hard-minimum reject, before the score is computed at all. `MinDistance*` is an `int`
/// widened to float; the left side came out of a `Mathf.Sqrt`, so a candidate sitting on the ring
/// is decided by the last bit of the GJK result.
#[cfg(test)]
pub(crate) fn too_close(
    settings: &Settings,
    info: &DistanceInfo,
    dungeon_min_distance: Option<f32>,
) -> bool {
    too_close_at(
        settings.min_distance_same_type as f32,
        settings.min_distance_different_type as f32,
        info,
        dungeon_min_distance,
    )
}

/// The same reject against thresholds supplied by the caller, which is what 287 does: `Process`
/// passes `RelaxDistance`-scaled values into `TryFindSpawn` rather than reading the fields there.
pub(crate) fn too_close_at(
    min_same_type: f32,
    min_different_type: f32,
    info: &DistanceInfo,
    dungeon_min_distance: Option<f32>,
) -> bool {
    info.min_same_type < min_same_type
        || info.min_different_type < min_different_type
        || dungeon_min_distance.is_some_and(|min| info.min_dungeon_entrance < min)
}

/// How the distance terms become a score. `PlaceMonuments` scores with [`Scoring::P287`];
/// `PlaceMonumentsRoadside` keeps the pre-287 spelling — checked against `Assembly-CSharp.dll`, its
/// `Mathf.RoundToInt(d * d * 2f)` is unchanged — so it passes [`Scoring::Legacy`] and is not a
/// straggler.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Scoring {
    /// `round(d*d*2)` and `round(e*e)`, added straight onto the priority base.
    Legacy,
    /// Protocol 287: the distance is normalised by `(float)World.Size` and the whole term is a
    /// fraction *of* the priority base. Carries that world size.
    P287(f32),
}

/// `PlaceMonuments.DistanceScoreScale`, `SameTypeDistanceWeight`, `DifferentTypeDistanceWeight`.
const DISTANCE_SCORE_SCALE: f32 = 1.0 / 60.0;
const SAME_TYPE_WEIGHT: f32 = 2.0;
const DIFFERENT_TYPE_WEIGHT: f32 = 1.0;

/// One 287 distance term: `RoundToInt((float)priorityScore * n * n * (1f/60f) * weight)`.
///
/// `n` is a float *local* in the C#, so the divide rounds; the product after it is one expression
/// and so evaluates wide (see the Mono narrowing rule in BIT-EXACT-METHOD), narrowing only at the
/// `RoundToInt` argument.
fn term_287(base: i32, distance: f32, world_size: f32, weight: f32) -> i32 {
    let n = distance / world_size;
    round_to_int(
        (base as f32 as f64
            * n as f64
            * n as f64
            * DISTANCE_SCORE_SCALE as f64
            * weight as f64) as f32,
    )
}

/// `num9`. Under [`Scoring::Legacy`] the two adjustments are `round(d*d*2)` and `round(e*e)` where
/// `d`/`e` are already square roots — the round trip is load-bearing, so this must not be
/// simplified to the squared distance the caller started from. See [`Scoring`] for 287.
pub(crate) fn score(settings: &Settings, info: &DistanceInfo, base: i32, scoring: Scoring) -> i32 {
    let mut num9 = base;
    if info.min_same_type != f32::MAX {
        let same = match scoring {
            Scoring::Legacy => round_to_int(
                (info.min_same_type as f64 * info.min_same_type as f64 * 2.0) as f32,
            ),
            Scoring::P287(world_size) => {
                term_287(base, info.min_same_type, world_size, SAME_TYPE_WEIGHT)
            }
        };
        match settings.distance_same_type {
            DistanceMode::Min => num9 -= same,
            DistanceMode::Max => num9 += same,
            DistanceMode::Any => {}
        }
    }
    if info.min_different_type != f32::MAX {
        let different = match scoring {
            Scoring::Legacy => round_to_int(
                (info.min_different_type as f64 * info.min_different_type as f64) as f32,
            ),
            Scoring::P287(world_size) => {
                term_287(base, info.min_different_type, world_size, DIFFERENT_TYPE_WEIGHT)
            }
        };
        match settings.distance_different_type {
            DistanceMode::Min => num9 -= different,
            DistanceMode::Max => num9 += different,
            DistanceMode::Any => {}
        }
    }
    num9
}

#[cfg(test)]
mod tests;
