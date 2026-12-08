//! One candidate through the reject, the score and the `||` gate chain.
//!
//! Split in three so a search can run the first two ahead of its serial walk: [`Search::measure`]
//! reads only the candidate and the spawns, [`Search::pure_gates`] only the candidate and the maps,
//! and [`Search::settle`] is the one part that reads the running best and writes the outcome.

use crate::stagekit::monument::checkplacement;
use crate::stagekit::monument::distanceinfo::{self, DistanceInfo, Placed, Spawn};
use crate::stagekit::monument::score::{self, Scoring, Settings};
use crate::terrain::sample::Sampler;
use crate::prefab::spawnfilter::SpawnFilter;
use crate::prefab::terrainanchor;
use crate::unity::Vec3;

use super::clock::Clock;
use super::gates::{
    boat_path, empty_rule_gates, environment_volume_checks, environment_volumes, height_blend_clear, snap_dungeon_entrance,
};
use super::{Candidate, DistanceModel, Gates, Outcome, Prefab, Scored, World};

/// Everything one call of the candidate loop holds fixed.
#[derive(Clone, Copy)]
pub(super) struct Search<'a> {
    pub(super) prefab: &'a Prefab,
    pub(super) group: &'a [Spawn],
    pub(super) placed: &'a Placed,
    pub(super) filter: &'a SpawnFilter,
    pub(super) settings: &'a Settings,
    pub(super) base: i32,
    pub(super) gates: Gates,
    /// Which `GetDistanceInfo` to run. The two stages declare different ones — see
    /// `distanceinfo::roadside_info` — and the choice decides which placed monuments count as the
    /// same type, so it cannot be inferred from the prefab.
    pub(super) distance: DistanceModel<'a>,
    pub(super) scoring: Scoring,
}

/// How far a candidate got through the distance half.
#[derive(Clone, Copy)]
pub(super) enum Measure {
    /// `distanceinfo::Reject` proved the reject from the centres, without a distance.
    Unmeasured,
    TooClose,
    Scored { info: DistanceInfo, score: i32 },
}

/// The three map-reading gates after the score test, and the position the anchors left.
#[derive(Clone, Copy)]
pub(super) struct Pure {
    past_filters: bool,
    past_anchors: bool,
    past_placement: bool,
    pos: Vec3,
}

impl Search<'_> {
    /// A large share of candidates die on `too_close_at` without ever reading a distance — so the
    /// thresholds go *in*, and `get_distance_info` is allowed to prove the reject from the centres
    /// and skip both GJK walks. See `distanceinfo::Reject`. The share is per instance, not a
    /// property of the family — `candidates` vs `measured` in the funnel reads it.
    pub(super) fn measure(&self, candidate: Candidate, clock: &mut Clock) -> Measure {
        let (prefab, gates) = (self.prefab, self.gates);
        let (info, dungeon_min) = match self.distance {
            DistanceModel::Monuments => {
                let dungeon_min = prefab.dungeon_entrance.map(|entrance| entrance.min_distance);
                let measured = Clock::time(clock.enabled, &mut clock.distance, || {
                    distanceinfo::get_distance_info(
                        self.group,
                        self.placed,
                        &prefab.folder,
                        prefab.bounds,
                        candidate.pos,
                        candidate.rot,
                        candidate.scale,
                        candidate.dungeon_pos,
                        distanceinfo::Reject {
                            same_type: gates.min_same_type,
                            different_type: gates.min_different_type,
                            dungeon_entrance: dungeon_min,
                        },
                    )
                });
                let Some(info) = measured else { return Measure::Unmeasured };
                (info, dungeon_min)
            }
            // `None`, and not because this stage has no dungeon entrances — it snaps to them below.
            // `PlaceMonumentsRoadside`'s reject test is the two distance clauses and nothing else; the
            // `minDistanceDungeonEntrance` term exists only in `PlaceMonuments`' DistanceInfo. It takes
            // no early reject either, so `measured` equals `candidates` for this model.
            DistanceModel::Roadside { fixed } => (distanceinfo::roadside_among(self.group, fixed), None),
        };
        if score::too_close_at(gates.min_same_type, gates.min_different_type, &info, dungeon_min) {
            return Measure::TooClose;
        }
        Measure::Scored { info, score: score::score(self.settings, &info, self.base, self.scoring) }
    }

    /// `!ApplyTerrainFilters || !ApplyTerrainAnchors || !CheckPlacement`, short-circuited in that
    /// order. `ApplyTerrainAnchors` takes `ref pos` and rewrites `pos.y`, so the filters see the
    /// unanchored position and `CheckPlacement` the anchored one.
    pub(super) fn pure_gates(&self, sampler: &Sampler, candidate: Candidate, clock: &mut Clock) -> Pure {
        let (prefab, timed) = (self.prefab, clock.enabled);
        let mut pure = Pure { past_filters: false, past_anchors: false, past_placement: false, pos: candidate.pos };
        // `None`, not `Some(filter)`: `Process` calls `ApplyTerrainFilters(pos, rot, scale)` and
        // leaves `globalFilter` at its `null` default, while the anchors and the checks below are
        // both passed `Filter` explicitly. `TerrainFilterEx` guards the global clause on
        // `globalFilter != null`, so this gate never consults it here. Passing it over-rejects every
        // prefab that carries a `TerrainFilter`.
        pure.past_filters = Clock::time(timed, &mut clock.filters, || {
            crate::prefab::terrain_checks::apply_terrain_filters(
                &prefab.terrain_filters,
                sampler,
                candidate.pos,
                candidate.rot,
                candidate.scale,
                None,
            )
        });
        pure.past_anchors = pure.past_filters
            && Clock::time(timed, &mut clock.anchors, || {
                terrainanchor::apply(
                    &prefab.anchors,
                    sampler,
                    Some(self.filter),
                    &mut pure.pos,
                    candidate.rot,
                    candidate.scale,
                )
            });
        pure.past_placement = pure.past_anchors
            && Clock::time(timed, &mut clock.placement, || {
                checkplacement::check_placement_with(
                    sampler,
                    prefab.bounds,
                    prefab.tier,
                    prefab.lake,
                    pure.pos,
                    candidate.rot,
                    candidate.scale,
                    self.gates.min_corners,
                    self.gates.allow_adjacent_tier,
                )
            });
        pure
    }

    /// The serial half: the score test against the running best, the funnel, and the gates that
    /// count into the outcome or hold their own state (the boat gate).
    ///
    /// `probed` is [`Self::pure_gates`] run ahead; `None` runs it here, and only if the score beats
    /// `best` — which is the C#'s short circuit either way, since the funnel counts from the
    /// result and never from whether the work was done.
    ///
    /// `None` means the caller continues, whether the candidate was rejected before scoring (no
    /// record) or scored and refused (record pushed). `Some` yields the score and the spawn to keep.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn settle(
        &self,
        index: usize,
        candidate: Candidate,
        measure: Measure,
        probed: Option<Pure>,
        sampler: &Sampler,
        world: World,
        // `World.Size`, for IsValidSpawnPosition's edge test. Separate from `Scoring::P287`, which
        // also carries it, because roadside scores with `Scoring::Legacy`, which does not.
        world_size: f32,
        best: i32,
        outcome: &mut Outcome,
    ) -> Option<(i32, Spawn)> {
        let prefab = self.prefab;
        outcome.funnel.candidates += 1;
        let (info, score) = match measure {
            Measure::Unmeasured => return None,
            Measure::TooClose => {
                outcome.funnel.measured += 1;
                return None;
            }
            Measure::Scored { info, score } => (info, score),
        };
        outcome.funnel.measured += 1;
        outcome.funnel.scored += 1;

        // The C# is one `||` chain, so the short-circuit order is load-bearing:
        // `num9 <= num7 || !ApplyTerrainFilters || !ApplyTerrainAnchors || !CheckPlacement`.
        let mut pos = candidate.pos;
        let mut dungeon_pos = candidate.dungeon_pos;
        let mut accepted = false;
        if score > best {
            let pure = match probed {
                Some(pure) => pure,
                None => self.pure_gates(sampler, candidate, &mut outcome.clock),
            };
            let funnel = &mut outcome.funnel;
            funnel.beat_best += 1;
            funnel.past_filters += u64::from(pure.past_filters);
            funnel.past_anchors += u64::from(pure.past_anchors);
            funnel.past_placement += u64::from(pure.past_placement);
            pos = pure.pos;
            accepted = pure.past_placement
                && snap_dungeon_entrance(
                    prefab,
                    &mut pos,
                    &mut dungeon_pos,
                    candidate.rot,
                    candidate.scale,
                    world_size,
                )
                // The second block, which `Process` runs *after* the snap above — so these see
                // the snapped position, not the anchored one.
                && height_blend_clear(prefab, sampler, pos, candidate.rot, candidate.scale)
                && crate::prefab::terrain_checks::apply_terrain_checks(
                    &prefab.terrain_checks,
                    sampler,
                    pos,
                    candidate.rot,
                    candidate.scale,
                    Some(self.filter),
                )
                && empty_rule_gates(prefab, &mut outcome.gates_skipped)
                && environment_volume_checks(prefab, world, pos, candidate.rot, candidate.scale, &mut outcome.environment_volumes_skipped)
                && environment_volumes(
                    prefab,
                    world,
                    pos,
                    candidate.rot,
                    candidate.scale,
                    &mut outcome.environment_volumes_skipped,
                )
                && boat_path(prefab, world, sampler, pos, candidate.rot, candidate.scale, &mut outcome.boat_checks_skipped);
        }
        outcome.funnel.accepted += u64::from(accepted);
        if outcome.record_scores {
            outcome.scores.push(Scored {
                prefab: index,
                pos: candidate.pos,
                rot: candidate.rot,
                scale: candidate.scale,
                min_same_type: info.min_same_type,
                min_different_type: info.min_different_type,
                score,
                best,
                accepted,
            });
        }
        if !accepted {
            return None;
        }
        Some((
            score,
            Spawn::new(
                prefab.folder.clone(),
                pos,
                candidate.rot,
                candidate.scale,
                prefab.bounds,
                prefab.dungeon_entrance.map(|_| dungeon_pos),
            ),
        ))
    }
}

/// One candidate, serially — `pub(crate)` for `roadside::place`, which drives its own outer loop.
///
/// `PlaceMonumentsRoadside` shares this gate chain exactly — the same `||` short-circuit, the same
/// anchored/unanchored split, the same dungeon snap — and differs only in where its candidates come
/// from and in its outer loop, which has no relaxation tiers and reshuffles per round. Keep one
/// copy of the chain.
#[allow(clippy::too_many_arguments)]
pub(crate) fn evaluate(
    prefab: &Prefab,
    index: usize,
    candidate: Candidate,
    group: &[Spawn],
    placed: &Placed,
    sampler: &Sampler,
    filter: &SpawnFilter,
    world: World,
    settings: &Settings,
    base: i32,
    best: i32,
    gates: Gates,
    distance: DistanceModel<'_>,
    scoring: Scoring,
    world_size: f32,
    outcome: &mut Outcome,
) -> Option<(i32, Spawn)> {
    let search = Search { prefab, group, placed, filter, settings, base, gates, distance, scoring };
    let measure = search.measure(candidate, &mut outcome.clock);
    search.settle(index, candidate, measure, None, sampler, world, world_size, best, outcome)
}
