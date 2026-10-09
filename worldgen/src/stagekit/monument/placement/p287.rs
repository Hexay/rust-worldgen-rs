//! Protocol 287's `PlaceMonuments.Process`: relaxation passes, `TryFindSpawn`, `PlaceRemainingMonuments`.

use crate::stagekit::monument::distanceinfo::{Placed, Spawn};
use crate::stagekit::monument::score::{self, Scoring};
use crate::terrain::sample::Sampler;
use crate::prefab::spawnfilter::SpawnFilter;
use crate::runtime::par::Par;
use crate::unity::round_to_int;

use super::evaluate::Search;
use super::search::try_find_spawn;
use super::{DistanceModel, Gates,Instance, Outcome, Prefab, Source, World, PLACEMENT_RUNGS};

/// `PlaceMonuments.RelaxationTiers` — the multiplier applied to both minimum distances on the
/// second and later blocks of eight passes.
const RELAXATION_TIERS: [f32; 4] = [1.0, 0.75, 0.5, 0.25];

/// `PlaceMonuments.RemainingAttemptMultiplier` × `Attempts` — the 40 000 `PlaceRemainingMonuments`
/// passes to `TryFindSpawn`.
const REMAINING_ATTEMPT_MULTIPLIER: usize = 4;

/// `PlaceMonuments.Process` on protocol 287.
///
/// Eight passes at full distance, then — only when at least one prefab is `Highest` priority —
/// four further blocks of eight at 1.0/0.75/0.5/0.25 relaxation. A pass is kept when it placed more
/// `Highest`-priority monuments than the incumbent, or the same number for a better total score.
/// Then `PlaceRemainingMonuments` walks the nine rungs for anything still unplaced.
pub(super) fn run_287(
    instance: &Instance,
    prefabs: &[Prefab],
    placed: &Placed,
    sampler: &Sampler,
    filter: &SpawnFilter,
    world: World,
    world_size: f32,
    par: Par,
    mut outcome: Outcome,
    mut source: impl Source,
) -> Outcome {
    let num6 = round_to_int(
        (instance.target_count as f64 * instance.target_count_multiplier as f64) as f32,
    );

    // `(float)World.Size` — the divisor in every 287 distance term.
    let scoring = Scoring::P287(world_size);
    let eligible = |prefab: &Prefab| world_size >= prefab.min_world_size;
    let required = |prefab: &Prefab| prefab.priority >= score::REQUIRED_PRIORITY;

    // `num7` — how many `Highest`-priority prefabs this map could take, capped by the target.
    let mut num7 = prefabs.iter().filter(|p| eligible(p) && required(p)).count() as i32;
    if num6 > 0 {
        num7 = num7.min(num6);
    }

    let mut best_group: Vec<Spawn> = Vec::new();
    // Which element of `prefabs` each kept spawn came from. `PlaceRemainingMonuments` tests
    // `spawn.prefab == prefab`, and `Prefab` declares no `==`/`Equals`, so that is *reference*
    // equality on the loaded array element — and `Prefab.Load` allocates one object per name slot,
    // so even two slots holding the same asset are distinct. The folder is a strictly coarser key.
    let mut best_slots: Vec<usize> = Vec::new();
    let mut num5 = 0i32; // required-priority placements in the incumbent
    let mut num4 = 0i64; // total score of the incumbent

    let num8 = 8 + if num7 > 0 { RELAXATION_TIERS.len() * 8 } else { 0 };
    'passes: for k in 0..num8 {
        let relaxed = k >= 8;
        if relaxed && num5 >= num7 {
            break;
        }
        let relaxation = if relaxed { RELAXATION_TIERS[(k - 8) / 8] } else { 1.0 };
        let num9 = score::relax_distance(instance.settings.min_distance_same_type, relaxation);
        let num10 =
            score::relax_distance(instance.settings.min_distance_different_type, relaxation);

        let mut group: Vec<Spawn> = Vec::new();
        let mut group_slots: Vec<usize> = Vec::new();
        let mut total = 0i64;
        let mut required_placed = 0i32;
        let mut abandoned = false;

        for (index, prefab) in prefabs.iter().enumerate() {
            if !eligible(prefab) {
                continue;
            }
            let is_required = required(prefab);
            let base = score::priority_base(prefab.priority);
            let gates = Gates {
                min_same_type: if is_required {
                    num9
                } else {
                    instance.settings.min_distance_same_type as f32
                },
                min_different_type: if is_required {
                    num10
                } else {
                    instance.settings.min_distance_different_type as f32
                },
                // `PlacementRungs[0]` — the main loop always uses the strictest rung.
                min_corners: PLACEMENT_RUNGS[0].1,
                allow_adjacent_tier: PLACEMENT_RUNGS[0].2,
            };
            let search = Search {
                prefab,
                group: &group,
                placed,
                filter,
                settings: &instance.settings,
                base,
                gates,
                distance: DistanceModel::Monuments,
                scoring,
            };
            match try_find_spawn(
                search, index, sampler, world, instance, world_size, instance.attempts, par,
                &mut outcome, &mut source,
            ) {
                Err(()) => break 'passes,
                Ok(Some((spawn, score))) => {
                    group.push(spawn);
                    group_slots.push(index);
                    total += i64::from(score);
                    if is_required {
                        required_placed += 1;
                    }
                }
                // A required prefab that cannot be placed abandons a *relaxed* pass outright —
                // the point of relaxing is to fit them all, so a pass that still cannot is no
                // improvement on the incumbent and must not replace it.
                Ok(None) if is_required && relaxed => {
                    abandoned = true;
                    break;
                }
                Ok(None) => {}
            }
            if num6 > 0 && group.len() as i32 >= num6 {
                break;
            }
        }

        if !abandoned
            && (required_placed > num5 || (required_placed == num5 && total > num4))
        {
            num5 = required_placed;
            num4 = total;
            best_group = group;
            best_slots = group_slots;
        }
    }

    place_remaining(
        instance, prefabs, &mut best_group, &mut best_slots, placed, sampler, filter, world,
        world_size, num6, par, &mut outcome, &mut source,
    );
    outcome.placed = best_group;
    outcome.slots = best_slots;
    outcome
}

/// `PlaceMonuments.PlaceRemainingMonuments` — one last try for every prefab the winning pass left
/// out, walking the nine rungs from strictest to loosest and stopping at the first that places it.
#[allow(clippy::too_many_arguments)]
fn place_remaining(
    instance: &Instance,
    prefabs: &[Prefab],
    spawns: &mut Vec<Spawn>,
    // The `prefabs` slot each entry of `spawns` came from — see `best_slots` in `run_287`.
    slots: &mut Vec<usize>,
    placed: &Placed,
    sampler: &Sampler,
    filter: &SpawnFilter,
    world: World,
    world_size: f32,
    target_count: i32,
    par: Par,
    outcome: &mut Outcome,
    source: &mut impl Source,
) {
    for (index, prefab) in prefabs.iter().enumerate() {
        if target_count > 0 && spawns.len() as i32 >= target_count {
            break;
        }
        if world_size < prefab.min_world_size {
            continue;
        }
        // `spawn.prefab == prefab` — reference equality on the loaded array element, which is the
        // slot index here. Comparing folders would skip every unplaced sibling in a multi-element folder.
        if slots.contains(&index) {
            continue;
        }
        let base = score::priority_base(prefab.priority);
        for (spacing, min_corners, allow_adjacent_tier) in PLACEMENT_RUNGS {
            let gates = Gates {
                min_same_type: score::relax_distance(
                    instance.settings.min_distance_same_type,
                    spacing,
                ),
                min_different_type: score::relax_distance(
                    instance.settings.min_distance_different_type,
                    spacing,
                ),
                min_corners,
                allow_adjacent_tier,
            };
            let search = Search {
                prefab,
                group: spawns,
                placed,
                filter,
                settings: &instance.settings,
                base,
                gates,
                distance: DistanceModel::Monuments,
                scoring: Scoring::P287(world_size),
            };
            let attempts = instance.attempts * REMAINING_ATTEMPT_MULTIPLIER;
            match try_find_spawn(
                search, index, sampler, world, instance, world_size, attempts, par, outcome, source,
            ) {
                Err(()) => return,
                Ok(Some((spawn, _))) => {
                    spawns.push(spawn);
                    slots.push(index);
                    break;
                }
                Ok(None) => {}
            }
        }
    }
}
