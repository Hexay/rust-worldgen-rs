//! `PlaceMonumentsRoadside.Process`' eight-round selection over the candidate groups.

use crate::runtime::par::Par;
use crate::stagekit::monument::distanceinfo::{roadside_fixed, Placed, RoadsideFixed};
use crate::unity::Vec3;

use super::{stream, Candidate};

/// One prefab and every candidate site its road connectors produced.
pub(crate) struct Group<'a> {
    pub(crate) prefab: &'a crate::stagekit::monument::placement::Prefab,
    /// Index into the caller's prefab array — what the outcome reports back.
    pub(crate) slot: usize,
    /// `prefab3.Object.transform.localScale`, read once per prefab. The C# copies it onto every
    /// `SpawnInfo`, but it cannot vary within a group — same prefab, same transform — so it is held
    /// here rather than repeated per candidate.
    pub(crate) scale: Vec3,
    /// `MonumentInfo.HasDungeonLink` for this prefab, resolved by the caller because the dump
    /// records it as `Option<bool>` and an absent flag is a refusal rather than a `false`.
    pub(crate) has_dungeon_link: bool,
    pub(crate) candidates: Vec<Candidate>,
}

/// What the eight rounds settled on.
#[derive(Default)]
pub(crate) struct Outcome {
    pub(crate) placed: Vec<crate::stagekit::monument::distanceinfo::Spawn>,
    pub(crate) slots: Vec<usize>,
    /// `(road, startIndex, endIndex)` per placement, in `placed` order — the `Straighten` calls the
    /// stage owes the roads once the winning round is known.
    pub(crate) straightened: Vec<(usize, i32, i32)>,
}

/// [`roadside_fixed`] for every candidate of every group, indexed as `groups` and `candidates` are.
fn fixed_distances(groups: &[Group], placed: &Placed, par: Par) -> Vec<Vec<RoadsideFixed>> {
    groups
        .iter()
        .map(|group| {
            let mut fixed: Vec<Option<RoadsideFixed>> = vec![None; group.candidates.len()];
            par.map1(&mut fixed, 1, |start, part| {
                for (site, slot) in group.candidates[start..].iter().zip(part) {
                    *slot = Some(roadside_fixed(
                        placed,
                        group.prefab.bounds,
                        group.has_dungeon_link,
                        site.position,
                        site.rotation,
                        group.scale,
                    ));
                }
            });
            fixed.into_iter().flatten().collect()
        })
        .collect()
}

/// `PlaceMonumentsRoadside.Process`' selection loop — eight rounds, best total wins.
///
/// <!-- spec: Assembly-CSharp/PlaceMonumentsRoadside#Process -->
/// ```csharp
/// for (int num11 = 0; num11 < 8; num11++) {
///     num9 = 0; a.Clear(); array7.Shuffle(ref seed);
///     foreach (SpawnInfoGroup spawnInfoGroup4 in array7) {
///         ... int num15 = 0; spawnInfoGroup4.candidates.Shuffle(ref seed);
///         for (int num16 = 0; num16 < candidates.Count; num16++) { ... }
///         if (num15 > 0) { a.Add(item3); num9 += num15; }
///         if (TargetCount > 0 && a.Count >= TargetCount) break;
///     }
///     if (num9 > num10) { num10 = num9; GenericsUtil.Swap(ref a, ref b); }
/// }
/// ```
///
/// # Where this differs from `PlaceMonuments`, and why it is its own loop
///
/// The gate chain is shared — [`crate::stagekit::monument::placement::evaluate`] is the same code both stages run. Four
/// things around it are not, and each would be wrong if this were hosted in `run_287`:
///
/// - **No relaxation tiers.** Eight passes flat, against 287's `8 + 4 × 8`.
/// - **The groups are reshuffled every round.** `PlaceMonuments` arranges its prefabs once.
/// - **The candidate list is reshuffled per group per round**, so the seed is consumed inside the
///   group loop rather than by drawing positions.
/// - **`num15` starts at 0, not `int.MinValue`**, and the keep test is `if (num15 > 0)` — so a
///   candidate whose score is zero or negative is never kept, where `PlaceMonuments` would keep the
///   least bad one it found.
///
/// The scoring itself is `Scoring::Legacy`, which `score::Scoring` already records as this
/// stage's — `RoundToInt(d * d * 2f)` with no world-size division, checked against the assembly.
///
/// # What is hoisted out of the rounds
///
/// A candidate is measured once per round, and all of that measure except the round's own
/// placements reads `placed` alone — so [`fixed_distances`] takes it once per candidate, up front
/// and in parallel. `candidates.Shuffle` then permutes indices into the group instead of the
/// candidates themselves, which draws the same stream: `ArrayEx.Shuffle` never reads an element.
#[allow(clippy::too_many_arguments)]
pub(crate) fn place(
    groups: &[Group],
    // `array7` — one entry per slot, each naming its group. This is what the shuffle permutes.
    order: &[usize],
    instance: &crate::stagekit::monument::placement::Instance,
    placed: &Placed,
    sampler: &crate::terrain::sample::Sampler,
    filter: &crate::prefab::spawnfilter::SpawnFilter,
    world: crate::stagekit::monument::placement::World,
    world_size: f32,
    seed: &mut u32,
    debug: &crate::runtime::inputs::Debug,
    par: Par,
    profile: &crate::runtime::profile::Shared,
) -> Outcome {
    let sites: u64 = groups.iter().map(|group| group.candidates.len() as u64).sum();
    let fixed = profile.time_over("roadside: fixed distances", sites, || fixed_distances(groups, placed, par));
    // Each group's candidate permutation, carried from round to round as the C#'s list is.
    let mut shuffled: Vec<Vec<u32>> =
        groups.iter().map(|group| (0..group.candidates.len() as u32).collect()).collect();
    let (min_corners, allow_adjacent_tier) = crate::stagekit::monument::placement::strictest_rung();
    let mut best = Outcome::default();
    let mut best_total = 0i64;
    // `array7.Shuffle` mutates the array itself, so round two shuffles round one's permutation
    // rather than the original order. Held outside the loop for exactly that reason.
    let mut order = order.to_vec();
    // `MAPX_ROADSIDE_PROBE` — the gate funnel summed over every round, in the units the game's own
    // placer-counters.json records, so a divergence names the gate that let the extra one through.
    let probe = debug.roadside_probe.is_some();
    let mut funnel = crate::stagekit::monument::placement::Funnel::default();
    let mut stream = stream::Stream::open(debug.roadside_stream.as_deref());

    for round_index in 0..8 {
        let mut total = 0i64;
        let mut round = Outcome::default();
        crate::prefab::order::shuffle(&mut order, seed);

        for &at in &order {
            let group = &groups[at];
            let prefab = group.prefab;
            if world_size < prefab.min_world_size {
                continue;
            }
            let base = crate::stagekit::monument::score::priority_base(prefab.priority);
            // `num15 = 0` — see the header. A score at or below zero is never kept.
            let mut group_best = 0i32;
            let mut item: Option<(crate::stagekit::monument::distanceinfo::Spawn, Candidate)> = None;
            let mut accepted = 0i32;

            crate::prefab::order::shuffle(&mut shuffled[at], seed);
            for &site in &shuffled[at] {
                let candidate = &group.candidates[site as usize];
                let attempt = crate::stagekit::monument::placement::Candidate {
                    pos: candidate.position,
                    rot: candidate.rotation,
                    scale: group.scale,
                    dungeon_pos: candidate.position,
                };
                let gates = crate::stagekit::monument::placement::Gates {
                    min_same_type: instance.settings.min_distance_same_type as f32,
                    min_different_type: instance.settings.min_distance_different_type as f32,
                    min_corners,
                    allow_adjacent_tier,
                };
                let mut outcome = crate::stagekit::monument::placement::Outcome {
                    record_scores: stream.is_some(),
                    ..Default::default()
                };
                let evaluated = crate::stagekit::monument::placement::evaluate(
                    prefab,
                    group.slot,
                    attempt,
                    &round.placed,
                    placed,
                    sampler,
                    filter,
                    world,
                    &instance.settings,
                    base,
                    group_best,
                    gates,
                    crate::stagekit::monument::placement::DistanceModel::Roadside {
                        fixed: &fixed[at][site as usize],
                    },
                    crate::stagekit::monument::score::Scoring::Legacy,
                    world_size,
                    &mut outcome,
                );
                funnel.beat_best += outcome.funnel.beat_best;
                funnel.past_filters += outcome.funnel.past_filters;
                funnel.past_anchors += outcome.funnel.past_anchors;
                funnel.past_placement += outcome.funnel.past_placement;
                funnel.accepted += outcome.funnel.accepted;
                if let Some(stream) = stream.as_mut() {
                    let distances =
                        outcome.scores.last().map(|s| (s.min_same_type, s.min_different_type));
                    stream.record(
                        round_index,
                        group.slot,
                        candidate.road,
                        round.placed.len(),
                        candidate.position,
                        candidate.rotation,
                        distances,
                        &outcome.funnel,
                    );
                }
                let Some((score, spawn)) = evaluated else { continue };
                group_best = score;
                item = Some((spawn, *candidate));
                accepted += 1;
                if accepted >= instance.individual_candidates
                    || instance.settings.distance_different_type
                        == crate::stagekit::monument::score::DistanceMode::Any
                {
                    break;
                }
            }

            if group_best > 0 {
                if let Some((spawn, candidate)) = item {
                    round.placed.push(spawn);
                    round.slots.push(group.slot);
                    round.straightened.push((
                        candidate.road,
                        candidate.path_start_index,
                        candidate.path_end_index,
                    ));
                    total += i64::from(group_best);
                }
            }
            if instance.target_count > 0 && round.placed.len() >= instance.target_count as usize {
                break;
            }
        }

        if probe {
            crate::say!("  roadside round {round_index}: placed {} total {total}", round.placed.len());
        }
        // `if (num9 > num10)` — strictly better, so the FIRST round to reach a total keeps it.
        if total > best_total {
            best_total = total;
            best = round;
        }
    }
    if probe {
        crate::say!(
            "  roadside funnel: filters {}  anchors {}  checks {}  accepted {}  \
             (game at 4500/1337: filters 30603 anchors 20229 checks 68)",
            funnel.beat_best, funnel.past_filters, funnel.past_placement, funnel.accepted
        );
    }
    best
}
