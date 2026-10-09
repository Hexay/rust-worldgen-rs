//! `GenerateDungeonBase.Process(uint seed)` itself — the per-entrance loop, minus the
//! `World.AddPrefab` pass, which the caller runs against a mutable context.
//!
//! The C# it transcribes is in the module header of [`super`]. The two things worth reading twice
//! are the 25-trial retry (which keeps the trial with the most *count-limited* links, and only then
//! the longest) and the prune loop, whose removal can un-socket a neighbour and so has to repeat.

use super::place::{place_segments, place_transitions};
use super::predicates::is_fully_occupied;
use super::{base_dump, Candidate, Rotations, Segment, TransitionCandidate, World, MAX_DEPTH, MAX_FLOOR};

/// The first indexed prefab carrying a gate the port does not run, if any.
///
/// **Scoped to `indexed`, not to the whole file.** One capture holds the rules for every
/// `GenerateDungeonBase` instance, so scanning all of `dungeonrules.json` fires on folders this run
/// never loads. `indexed` is derived from the record's own four folder names, so a folder added
/// later is covered automatically: this is a scope, not an allowlist. A gate on a prefab that *is*
/// indexed is still a stop, never a warning.
pub(super) fn first_unported<'a>(
    prefabs: &[&'a base_dump::Prefab],
    indexed: &[usize],
) -> Option<&'a base_dump::Prefab> {
    indexed.iter().map(|index| prefabs[*index]).find(|p| p.has_unported_rules)
}

/// Returns `segmentsTotal` in order — including the entrance start segments and the transitions,
/// which are never spawned as `DungeonBase`. The caller derives the spawn list from it, and
/// [`super::score`] compares the whole thing against `dungeon.json`.
pub(super) fn assemble<'a>(
    world: &mut World<'a>,
    record: &'a base_dump::Run,
    mut seed: u32,
) -> Result<Vec<Segment>, String> {
    // One slot per element of the array `Prefab.Load` returned, duplicates included — see
    // [`base_dump::folder`] for why collapsing them moves every later draw.
    let index_of = |name: &str| base_dump::folder(&world.prefabs, name);

    let entrance_ids = index_of(&record.entrance_folder)?;
    let link_ids = index_of(&record.link_folder)?;
    let end_ids = index_of(&record.end_folder)?;
    let transition_ids = index_of(&record.transition_folder)?;

    let indexed: Vec<usize> =
        entrance_ids.iter().chain(&link_ids).chain(&end_ids).chain(&transition_ids).copied().collect();
    if let Some(prefab) = first_unported(&world.prefabs, &indexed) {
        return Err(format!(
            "{} carries a TerrainFilter/Check/WaterCheck/EnvironmentVolumeCheck this stage's port \
             does not run",
            prefab.name
        ));
    }

    // The link arena: entrance links first, then every folder's component, deduped by instance id.
    // Built into a local because `world.prefabs[..]` and `&mut world.links` are the same borrow.
    let mut links: Vec<&'a base_dump::Link> = Vec::new();
    for entrance in &record.entrances {
        intern(&mut links, &entrance.link);
    }
    for index in entrance_ids.iter().chain(&link_ids).chain(&end_ids) {
        let prefab: &'a base_dump::Prefab = world.prefabs[*index];
        if let Some(link) = prefab.link.as_ref() {
            intern(&mut links, link);
        }
    }
    world.links = links;

    let candidates = |ids: &[usize], world: &World| -> Result<Vec<Candidate>, String> {
        ids.iter()
            .map(|index| {
                let prefab = world.prefabs[*index];
                // Stop, and never skip. `Prefab.Load<T>` does not filter — it returns one entry per
                // prefab in the folder with `GetComponent<T>()` possibly null — but all three
                // consumers (`PlaceSegments`, `PlaceTransitions`, `Place`) dereference
                // `prefab.Component` with no null guard, so a component-less prefab in one of these
                // folders is a NullReferenceException in the game, not a tolerated entry.
                //
                // Dropping it instead would be worse than either: `prefabs.Shuffle(ref seed)` draws
                // `2 * array.Length` randoms, so a shorter array desynchronises every later draw.
                // In practice this only fires on a capture whose links were not dumped.
                let link = prefab.link.as_ref().ok_or_else(|| {
                    format!(
                        "{} has no DungeonBaseLink. The game dereferences Prefab<T>.Component \
                         unguarded here, so this is either an impossible folder or — far more \
                         likely — a capture whose links were never dumped. Check the \
                         'dungeon dump: N prefabs, M with a component' line in the server log.",
                        prefab.name
                    )
                })?;
                Ok(Candidate {
                    prefab: *index,
                    link: world.links.iter().position(|l| l.id == link.id).unwrap(),
                })
            })
            .collect()
    };
    // Declared out here, not per entrance: `Shuffle` permutes these arrays in place and the next
    // call inherits the permutation.
    let mut entrance_array = candidates(&entrance_ids, world)?;
    let mut link_array = candidates(&link_ids, world)?;
    let mut end_array = candidates(&end_ids, world)?;
    // Stop, and never skip, for the reason spelled on `candidates`: `PlaceTransitions` reads
    // `prefab.Component.Type` unguarded, and a dropped entry would shorten the array `Shuffle`
    // permutes.
    let mut transition_array: Vec<TransitionCandidate> = transition_ids
        .iter()
        .map(|index| {
            let prefab = world.prefabs[*index];
            let transition = prefab.transition.ok_or_else(|| {
                format!("{} has no DungeonBaseTransition — see the dump's component count", prefab.name)
            })?;
            Ok(TransitionCandidate { prefab: *index, transition })
        })
        .collect::<Result<_, String>>()?;

    let mut rotations = Rotations::new();
    let mut total: Vec<Segment> = Vec::new();

    for entrance in &record.entrances {
        let start_link = world.links.iter().position(|l| l.id == entrance.link.id).unwrap();
        for connect in &entrance.connect_types {
            if *connect != record.connection_type {
                continue;
            }
            // `uint seed2 = seed++` — the *old* value seeds this connect.
            let mut rng = seed;
            seed = seed.wrapping_add(1);

            let start = Segment {
                position: entrance.position,
                rotation: entrance.rotation,
                prefab: None,
                link: Some(start_link),
                score: 0,
                cost: 0,
                floor: 0,
                origin: super::Origin::default(),
            };

            let mut list: Vec<Segment> = Vec::new();
            let mut best = 0usize;
            for _ in 0..25 {
                let mut trial = vec![start];
                place_segments(
                    world, &mut rotations, &mut rng, i32::MAX, MAX_DEPTH, MAX_FLOOR, true, false,
                    &mut trial, &mut link_array, &total,
                );
                let scored = trial
                    .iter()
                    .filter(|s| world.link(s).is_some_and(|l| l.max_count_local != -1))
                    .count();
                if scored > best || (scored == best && trial.len() > list.len()) {
                    list = trial;
                    best = scored;
                }
            }

            // `OrderByDescending` is a *stable* sort, and `Comparer<float>.Default` puts NaN below
            // everything — `descending` spells both.
            if list.len() > 5 {
                descending(&mut list, |s| (s.position - start.position).sqr_magnitude_2d());
                place_segments(
                    world, &mut rotations, &mut rng, 1, 4, MAX_FLOOR, true, false, &mut list,
                    &mut entrance_array, &total,
                );
            }
            if list.len() > 25 {
                let end = list[list.len() - 1];
                descending(&mut list, |s| {
                    let a = (s.position - start.position).sqr_magnitude_2d();
                    let b = (s.position - end.position).sqr_magnitude_2d();
                    crate::unity::min(a, b)
                });
                place_segments(
                    world, &mut rotations, &mut rng, 1, 5, MAX_FLOOR, true, false, &mut list,
                    &mut entrance_array, &total,
                );
            }

            // Drop every free link (`Cost <= 0`) that is not fully socketed, repeatedly: removing
            // one can un-socket its neighbour, which is why the outer loop exists.
            let mut changed = true;
            while changed {
                changed = false;
                let mut k = 0;
                while k < list.len() {
                    let segment = list[k];
                    let link = world.link(&segment);
                    if link.is_some_and(|l| l.cost <= 0) && !is_fully_occupied(world, &list, k) {
                        list.remove(k);
                        changed = true;
                    } else {
                        k += 1;
                    }
                }
            }

            place_segments(
                world, &mut rotations, &mut rng, i32::MAX, i32::MAX, 3, true, true, &mut list,
                &mut end_array, &total,
            );
            place_transitions(world, &mut rng, &mut list, &mut transition_array);
            total.extend(list);
        }
    }

    Ok(total)
}

fn intern<'a>(links: &mut Vec<&'a base_dump::Link>, link: &'a base_dump::Link) {
    if !links.iter().any(|l| l.id == link.id) {
        links.push(link);
    }
}

/// A stable descending sort under `Comparer<float>.Default`: NaN sorts below every number and
/// `-0.0` ties with `0.0`, neither of which `f32::total_cmp` gives.
pub(super) fn descending(list: &mut [Segment], key: impl Fn(&Segment) -> f32) {
    let keyed: Vec<f32> = list.iter().map(&key).collect();
    let mut order: Vec<usize> = (0..list.len()).collect();
    order.sort_by(|a, b| dotnet_compare(keyed[*b], keyed[*a]));
    let sorted: Vec<Segment> = order.iter().map(|i| list[*i]).collect();
    list.copy_from_slice(&sorted);
}

pub(super) fn dotnet_compare(a: f32, b: f32) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    if a < b {
        Ordering::Less
    } else if a > b {
        Ordering::Greater
    } else if a == b {
        Ordering::Equal
    } else if a.is_nan() {
        if b.is_nan() { Ordering::Equal } else { Ordering::Less }
    } else {
        Ordering::Greater
    }
}
