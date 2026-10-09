//! `SpawnAlong` and `SpawnSide` — the two passes that march the path at fixed spacing, plus the
//! neighbour-aligned second pass they defer to.
//!
//! Both draw the filter roll and the density roll *before* deciding anything, and both leave
//! `previous` where it was on a rejected candidate, so spacing is measured from the last accepted
//! point rather than from where the march stood.

use super::objects::{Alignment, PathObject, Side, SideObject};
use super::spawn::{normalized, point_on, spawn_chosen, spawn_object};
use super::World;
use crate::prefab::assetrules::LoadedPrefab;
use crate::unity::lookrotation::look_rotation;
use crate::stagekit::path::PathList;
use crate::math::seed;
use crate::prefab::spawnfilter::SpawnFilter;
use crate::unity::{v3, Vec3};

/// `SpawnAlong` — one candidate every `Distance` along the trimmed path, jittered by `Dithering`.
pub(crate) fn spawn_along(world: &mut World, path: &PathList, object: &PathObject, prefabs: &[LoadedPrefab]) {
    if object.folder.is_empty() || prefabs.is_empty() {
        return;
    }
    let up = v3(0.0, 1.0, 0.0);
    let mut previous = path.path.start_point();
    let mut neighbours: Vec<Vec3> = Vec::new();
    let step = object.distance * 0.25;
    let half = object.distance * 0.5;
    let from = path.path.start_offset() + half;
    let to = path.path.length - path.path.end_offset() - half;

    let mut at = from;
    while at <= to {
        let point = point_on(path, at);
        if (point - previous).magnitude() < object.distance {
            at += step;
            continue;
        }
        let tangent = path.path.get_tangent(at, crate::unity::slerp::Model::default());
        let inward = crate::unity::quat::rot90().rotate(tangent);
        let mut candidate = point;
        candidate.x += seed::range_f32(&mut world.seed, -object.dithering, object.dithering);
        candidate.z += seed::range_f32(&mut world.seed, -object.dithering, object.dithering);
        let (norm_x, norm_z) = normalized(world, candidate);

        if object.filter.factor(&world.sampler(), norm_x, norm_z, true, 0.0)
            < seed::value(&mut world.seed)
        {
            at += step;
            continue;
        }
        if object.density >= seed::value(&mut world.seed) {
            candidate.y = world.sampler().get_height_norm(norm_x, norm_z);
            let rotation = match object.alignment {
                Alignment::None => crate::unity::quat::IDENTITY,
                Alignment::Forward => look_rotation(tangent, up),
                Alignment::Inward => look_rotation(inward, up),
                Alignment::Neighbor => {
                    neighbours.push(candidate);
                    previous = point;
                    at += step;
                    continue;
                }
            };
            if !spawn_object(world, prefabs, candidate, rotation, Some(&object.filter)) {
                at += step;
                continue;
            }
        }
        previous = point;
        at += step;
    }
    if !neighbours.is_empty() {
        spawn_neighbor_aligned(world, prefabs, &neighbours, &object.filter);
    }
}

/// `SpawnSide` — the same march, offset to one or both shoulders. The two slots alternate: a
/// successful spawn on the left makes the right the *first* slot tried at the next station, which
/// is what makes roadside objects zigzag rather than line one verge.
pub(crate) fn spawn_side(world: &mut World, path: &PathList, object: &SideObject, prefabs: &[LoadedPrefab]) {
    if object.folder.is_empty() || prefabs.is_empty() {
        return;
    }
    let up = v3(0.0, 1.0, 0.0);
    let arm = path.width * 0.5 + object.offset;
    let offsets = [-arm, arm];
    let mut last_slot = 0usize;
    let mut previous = path.path.start_point();
    let mut neighbours: Vec<Vec3> = Vec::new();
    let step = object.distance * 0.25;
    let half = object.distance * 0.5;
    let from = path.path.start_offset() + half;
    let to = path.path.length - path.path.end_offset() - half;

    let mut at = from;
    while at <= to {
        let point = point_on(path, at);
        if (point - previous).magnitude() < object.distance {
            at += step;
            continue;
        }
        let tangent = path.path.get_tangent(at, crate::unity::slerp::Model::default());
        let normal = crate::unity::quat::rot90().rotate(tangent);
        for i in 0..offsets.len() {
            let slot = (last_slot + i) % offsets.len();
            if (object.side == Side::Left && slot != 0) || (object.side == Side::Right && slot != 1) {
                continue;
            }
            let signed = offsets[slot];
            let mut candidate = point;
            candidate.x = shoulder(candidate.x, normal.x, signed);
            candidate.z = shoulder(candidate.z, normal.z, signed);
            let (norm_x, norm_z) = normalized(world, candidate);

            if object.filter.factor(&world.sampler(), norm_x, norm_z, true, 0.0)
                < seed::value(&mut world.seed)
            {
                continue;
            }
            if object.density >= seed::value(&mut world.seed) {
                candidate.y = world.sampler().get_height_norm(norm_x, norm_z);
                let rotation = match object.alignment {
                    // LookRotation(Vector3.zero): degenerate, and Unity returns identity.
                    Alignment::None => look_rotation(v3(0.0, 0.0, 0.0), up),
                    Alignment::Forward => look_rotation(tangent * signed, up),
                    Alignment::Inward => look_rotation(tangent * signed, up).mul(super::rot270()),
                    Alignment::Neighbor => {
                        neighbours.push(candidate);
                        last_slot = slot;
                        previous = point;
                        if object.side == Side::Any {
                            break;
                        }
                        continue;
                    }
                };
                if !spawn_object(world, prefabs, candidate, rotation, Some(&object.filter)) {
                    continue;
                }
            }
            last_slot = slot;
            previous = point;
            if object.side == Side::Any {
                break;
            }
        }
        at += step;
    }
    if !neighbours.is_empty() {
        spawn_neighbor_aligned(world, prefabs, &neighbours, &object.filter);
    }
}

/// One axis of `vector4.x += vector3.x * num9` — the step that walks a candidate out to a shoulder.
///
/// The product and the sum are one expression stored into a `float` field, so Mono evaluates both
/// wide and narrows once; spelled in f32 the product rounds first and lands ±1 ulp out in x or z.
/// See the narrowing points in [`crate::unity`].
pub(super) fn shoulder(axis: f32, normal: f32, signed: f32) -> f32 {
    (axis as f64 + normal as f64 * signed as f64) as f32
}

/// `SpawnObjectsNeighborAligned` — each banked position faces from its previous neighbour to its
/// next, so a run of telephone poles follows the road rather than each pole facing its own tangent.
///
/// This is also the only spawn path that runs `ApplySequenceReplacement`, and the only one that
/// keeps a list of what it has already placed for the rule to read.
fn spawn_neighbor_aligned(
    world: &mut World,
    prefabs: &[LoadedPrefab],
    positions: &[Vec3],
    filter: &SpawnFilter,
) {
    if positions.len() < 2 {
        return;
    }
    let mut sequence: Vec<usize> = Vec::new();
    for i in 0..positions.len() {
        let previous = positions[i.saturating_sub(1)];
        let next = positions[(i + 1).min(positions.len() - 1)];
        let rotation = look_rotation((next - previous).xz3d(), v3(0.0, 1.0, 0.0));

        let drawn = seed::range_i32(&mut world.seed, 0, prefabs.len() as i32) as usize;
        let chosen = replacement(prefabs, drawn, &sequence, positions.len(), i);
        if spawn_chosen(world, prefabs, chosen, positions[i], rotation, Some(filter)) {
            sequence.push(chosen);
        }
    }
}

/// `PathSequencePowerline.ApplySequenceReplacement` — the platform/pylon alternation.
///
/// A pylon becomes a platform at either end of the run and after two plain pylons; a platform
/// becomes a pylon when the run is short, when it would be the second platform in a row, or at the
/// last index. `sequence` holds only the prefabs that actually spawned.
pub(super) fn replacement(
    prefabs: &[LoadedPrefab],
    drawn: usize,
    sequence: &[usize],
    path_length: usize,
    path_index: usize,
) -> usize {
    use crate::prefab::assetrules::SequenceRule::{Powerline, PowerlinePlatform};
    let Some(rule) = prefabs[drawn].sequence else { return drawn };

    let swap = match rule {
        Powerline => {
            path_length >= 3
                && (sequence.is_empty()
                    || path_index == path_length - 1
                    || count_to(prefabs, sequence, PowerlinePlatform) >= 2)
        }
        PowerlinePlatform => {
            if path_length < 3 {
                true
            } else {
                let seen = count_to(prefabs, sequence, PowerlinePlatform);
                seen < 2 && seen != sequence.len() && path_index < path_length - 1
            }
        }
    };
    if !swap {
        return drawn;
    }
    let wanted = if rule == PowerlinePlatform { Powerline } else { PowerlinePlatform };
    // `GetPrefabOfType`: the first option that either matches the rule **or carries no
    // PathSequencePowerline at all**. Both clauses, and the first hit wins.
    prefabs
        .iter()
        .position(|p| p.sequence.is_none() || p.sequence == Some(wanted))
        .unwrap_or(drawn)
}

/// `GetIndexCountToRule` — how many sequenced prefabs sit between the end of the run and the most
/// recent one carrying `rule`. Prefabs with no sequence are skipped without counting.
fn count_to(
    prefabs: &[LoadedPrefab],
    sequence: &[usize],
    rule: crate::prefab::assetrules::SequenceRule,
) -> usize {
    let mut count = 0;
    for index in sequence.iter().rev() {
        match prefabs[*index].sequence {
            Some(found) if found == rule => break,
            Some(_) => count += 1,
            None => {}
        }
    }
    count
}
