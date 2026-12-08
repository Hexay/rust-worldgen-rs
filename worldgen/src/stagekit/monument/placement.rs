//! The `PlaceMonuments` attempt loop: 8 groups × every prefab × up to 10 000 candidates.
//!
//! Ported from docs/spec/PLACEMENT-SPEC.md §1. The loop is here rather than in [`crate::stagekit::monument::replay`]
//! because **acceptance feeds back into the draw stream**: the candidate loop breaks once
//! `IndividualCandidates` acceptances land, or after the *first* when `DistanceDifferentType` is
//! `Any` — so a wrongly-scored candidate does not merely misplace a monument, it truncates the
//! stream and everything after it is drawn against the wrong prefab. A replay that ignores the
//! gates can only stay exact while no acceptance falls inside the captured window.
//!
//! A rule gate with no ported body is counted in [`Outcome::gates_skipped`] rather than passed
//! silently — a non-zero count means untested, not passed. See docs/spec/PLACEMENT-SPEC.md §4.
//!
//! The gate *ordering* is reproduced exactly, because it is observable without the
//! gates themselves: `ApplyTerrainFilters` runs **before** `ApplyTerrainAnchors`, and the anchors
//! rewrite `pos.y` by reference, so a filter that ran after them would see a different position.
//!
//! **A missing gate is not a missing rule array.** `CheckEnvironmentVolumes` reads no attribute
//! list — it walks the prefab's own `EnvironmentVolume` children — so no counter here can flag its
//! absence. See [`gates::environment_volumes`]. When a candidate is rejected for a reason
//! none of the counters name, the gate to look for is one that takes its input from somewhere other
//! than `monuments.json`'s rule arrays.

mod clock;
mod evaluate;
mod gates;
mod p287;
mod search;
mod types;

pub(crate) use evaluate::evaluate;
pub use types::{Attempt, Candidate, Exec, Funnel, Instance, Outcome, Prefab, Scored, Source, World};
pub(crate) use types::HeightBlend;

use crate::stagekit::monument::distanceinfo::Placed;
use crate::terrain::sample::Sampler;
use crate::prefab::spawnfilter::SpawnFilter;
use p287::run_287;

/// `PlaceMonuments.PlacementRungs` — `(spacing, minCorners, allowAdjacentTier)`, walked in order by
/// `PlaceRemainingMonuments` until one places the prefab.
const PLACEMENT_RUNGS: [(f32, i32, bool); 9] = [
    (1.0, 3, false),
    (0.75, 3, false),
    (0.5, 3, false),
    (1.0, 2, false),
    (0.5, 2, false),
    (1.0, 1, false),
    (0.5, 1, false),
    (1.0, 3, true),
    (0.5, 3, true),
];

/// The thresholds and `CheckPlacement` options one call to the candidate loop runs under; they vary
/// per pass and per rung.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Gates {
    pub(crate) min_same_type: f32,
    pub(crate) min_different_type: f32,
    pub(crate) min_corners: i32,
    pub(crate) allow_adjacent_tier: bool,
}

/// Which stage's `GetDistanceInfo` a candidate is measured with.
#[derive(Clone, Copy, Debug)]
pub(crate) enum DistanceModel<'a> {
    Monuments,
    /// Carries the candidate's `roadside_fixed`, which took `MonumentInfo.HasDungeonLink` as an
    /// argument rather than reading it off [`Prefab`], so there is no field for a caller to leave
    /// unset. The dump records it as `Option<bool>` and an absent flag has to be a refusal — see
    /// [`crate::prefab::monument::MonumentPrefab::has_dungeon_link`] — which a struct field would
    /// quietly turn into a `false`.
    Roadside { fixed: &'a crate::stagekit::monument::distanceinfo::RoadsideFixed },
}

/// `PlacementRungs[0]`, the strictest rung — what both stages' main loops use.
pub(crate) fn strictest_rung() -> (i32, bool) {
    (PLACEMENT_RUNGS[0].1, PLACEMENT_RUNGS[0].2)
}

/// Runs the loop. `source` supplies the innermost `for k` loop's iterations — see [`Source`].
///
/// `record_scores` collects the per-candidate stream — see [`Outcome::record_scores`]. A caller with
/// no recording to diff it against passes `false`.
#[allow(clippy::too_many_arguments)]
pub fn run(
    instance: &Instance,
    prefabs: &[Prefab],
    placed: &Placed,
    sampler: &Sampler,
    filter: &SpawnFilter,
    world: World,
    world_size: f32,
    record_scores: bool,
    exec: Exec,
    source: impl Source,
) -> Outcome {
    let clock = clock::Clock { enabled: exec.timed, ..Default::default() };
    let outcome = Outcome { record_scores, clock, ..Outcome::default() };
    run_287(instance, prefabs, placed, sampler, filter, world, world_size, exec.par, outcome, source)
}
