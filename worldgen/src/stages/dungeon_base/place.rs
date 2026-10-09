//! `PlaceSegments`, `Place` and `PlaceTransitions` — the three methods that draw randomness.
//!
//! Every `SeedRandom.Range` and every `Shuffle` in the stage is in this file, and their order is
//! the whole of what the port has to get right. Three of them are easy to lose:
//!
//! - `SeedRandom.Range(ref seed, 0, Sockets.Count)` is drawn **before** the socket loop and once
//!   per segment, even when the loop then rejects every socket.
//! - `prefabs.Shuffle(ref seed)` is drawn once per *socket*, not once per segment.
//! - `rotations.Shuffle(ref seed)` is drawn once per matching socket *of the candidate*, and it
//!   permutes a stage member array whose state outlives the call.

use super::predicates::{
    check_outside_terrain, count_global, count_local, is_blocked, is_occupied, neighbour_matches,
    socket_matches,
};
use super::{base_dump, Candidate, Rotations, Segment, TransitionCandidate, World};
use crate::unity::obb;
use super::{FORWARD, UP};
use crate::unity::lookrotation::look_rotation_forced_up;
use crate::prefab::order;
use crate::unity::quat::Quat;
use crate::math::seed;
use crate::unity::Vec3;

#[allow(clippy::too_many_arguments)]
pub(super) fn place_segments(
    world: &World,
    rotations: &mut Rotations,
    rng: &mut u32,
    count: i32,
    budget: i32,
    floors: i32,
    attach_to_female: bool,
    attach_to_male: bool,
    segments: &mut Vec<Segment>,
    prefabs: &mut [Candidate],
    total: &[Segment],
) {
    let mut placed = 0;
    let mut i = 0;
    // `segments.Count` is re-read every iteration and the loop appends, so a segment placed here is
    // itself grown from later in the same call.
    while i < segments.len() {
        let segment = segments[i];
        i += 1;
        if segment.cost >= budget {
            continue;
        }
        let Some(link) = world.link(&segment) else { continue };
        let n = link.sockets.len() as i32;
        let offset = seed::range_i32(rng, 0, n);
        for j in 0..n {
            let socket = &link.sockets[((j + offset) % n) as usize];
            if !(socket.female && attach_to_female) && !(socket.male && attach_to_male) {
                continue;
            }
            let position = segment.position + segment.rotation.rotate(socket.local_position);
            let rotation = segment.rotation.mul(socket.local_rotation);
            if is_occupied(world, segments, socket.id, position) {
                continue;
            }
            order::shuffle(prefabs, rng);

            // A snapshot to iterate: `place` re-enters `world` and `rotations`, and the shuffle
            // above already applied the permutation the next call inherits.
            let order: Vec<Candidate> = prefabs.to_vec();
            let mut best: Option<Segment> = None;
            for candidate in order {
                let component = world.links[candidate.link];
                if component.max_count_local == 0
                    || component.max_count_global == 0
                    || (component.max_floor >= 0 && segment.floor > component.max_floor)
                {
                    continue;
                }
                let cost = segment.cost + component.cost;
                if cost > budget {
                    continue;
                }
                let floor = segment.floor + socket_floor(socket.kind);
                if floor > floors {
                    continue;
                }
                // Before the count gates, and it draws — the C# `&&`-chain calls Place first.
                let Some((position, rotation, score, origin)) =
                    place(world, rotations, rng, segments, socket, position, rotation, candidate)
                else {
                    continue;
                };
                if (component.max_count_local > 0
                    && count_local(world, segments, component) >= component.max_count_local)
                    || (component.max_count_global > 0
                        && count_global(world, segments, total, component)
                            >= component.max_count_global)
                {
                    continue;
                }
                let made = Segment {
                    position,
                    rotation,
                    prefab: Some(candidate.prefab),
                    link: Some(candidate.link),
                    score,
                    cost,
                    floor,
                    origin,
                };
                match best {
                    None => best = Some(made),
                    Some(previous) if previous.score < made.score => best = Some(made),
                    Some(_) => {}
                }
            }
            if let Some(made) = best {
                segments.push(made);
                placed += 1;
                if placed >= count {
                    return;
                }
            }
        }
    }
}

/// `GetSocketFloor` — only a vertical socket changes floor. A pillar reads like a vertical joint
/// and is not one.
pub(super) fn socket_floor(kind: base_dump::SocketType) -> i32 {
    i32::from(kind == base_dump::SocketType::Vertical)
}

/// `Place`. Returns the winning pose and its socket-match score, or `None` when nothing scored.
///
/// `linkPos` starts at `Vector3.one`, not `Vector3.zero`, in the C#; it is unobservable because the
/// method's `out` values are only read when it returns true, which needs `linkScore > 0`.
#[allow(clippy::too_many_arguments)]
fn place(
    world: &World,
    rotations: &mut Rotations,
    rng: &mut u32,
    segments: &[Segment],
    target: &base_dump::Socket,
    target_position: Vec3,
    target_rotation: Quat,
    candidate: Candidate,
) -> Option<(Vec3, Quat, i32, super::Origin)> {
    let component = world.links[candidate.link];
    let n = component.sockets.len() as i32;
    let offset = seed::range_i32(rng, 0, n);

    let mut best: Option<(Vec3, Quat, i32, super::Origin)> = None;
    let mut score = 0;
    for i in 0..n {
        let socket = &component.sockets[((i + offset) % n) as usize];
        if socket.kind != target.kind
            || ((!socket.male || !target.female) && (!socket.female || !target.male))
        {
            continue;
        }
        for rotation in rotations.shuffled(socket.kind, rng) {
            let (from, to) = (-socket.forward, target_rotation.rotate(FORWARD));
            let mut aligned = obb::from_to_rotation(from, to);
            if socket.kind != base_dump::SocketType::Vertical {
                aligned = look_rotation_forced_up(aligned.rotate(FORWARD), UP);
            }
            let final_rotation = rotation.mul(aligned);
            let position = target_position - final_rotation.rotate(socket.local_position);
            if is_blocked(world, segments, component, position, final_rotation) {
                continue;
            }
            let matches = socket_matches(world, segments, component, position, final_rotation);
            // `>` not `>=`, so the *first* rotation to reach a score keeps it.
            if matches > score
                && check_outside_terrain(
                    world,
                    world.prefabs[candidate.prefab],
                    position,
                    final_rotation,
                )
            {
                score = matches;
                let origin = super::Origin {
                    from,
                    to,
                    pre: rotation,
                    vertical: socket.kind == base_dump::SocketType::Vertical,
                };
                best = Some((position, final_rotation, matches, origin));
            }
        }
    }
    best
}

/// `PlaceTransitions` — fills every socket whose two neighbours match a transition's
/// `Neighbour1`/`Neighbour2`. Its segments carry no link, which is why every count and socket
/// helper in [`super::predicates`] is null-tolerant.
pub(super) fn place_transitions(
    world: &World,
    rng: &mut u32,
    segments: &mut Vec<Segment>,
    prefabs: &mut [TransitionCandidate],
) {
    // Captured before the loop: transitions appended here are not themselves walked.
    let count = segments.len();
    for i in 0..count {
        let segment = segments[i];
        let Some(link) = world.link(&segment) else { continue };
        let n = link.sockets.len() as i32;
        let offset = seed::range_i32(rng, 0, n);
        for j in 0..n {
            let socket = &link.sockets[((j + offset) % n) as usize];
            let position = segment.position + segment.rotation.rotate(socket.local_position);
            let rotation = segment.rotation.mul(socket.local_rotation);
            order::shuffle(prefabs, rng);
            let order: Vec<TransitionCandidate> = prefabs.to_vec();
            for candidate in order {
                if socket.kind == candidate.transition.kind
                    && neighbour_matches(world, segments, &candidate.transition, position)
                {
                    segments.push(Segment {
                        position,
                        rotation,
                        prefab: Some(candidate.prefab),
                        link: None,
                        score: 0,
                        cost: 0,
                        floor: 0,
                        origin: super::Origin::default(),
                    });
                    break;
                }
            }
        }
    }
}
