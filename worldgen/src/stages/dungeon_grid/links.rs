//! Phase 6 — the elevator/stairwell chains that join an entrance on the surface to its station.
//!
//! Each `PathLink` grows two segment lists towards each other, `downwards` from the entrance and
//! `upwards` from the station, until the remaining gap `vector4` is under a metre or both sides have
//! stalled eight times. Two passes: `b2 = (0,1,0)` closes the vertical gap first, then `(1,1,1)`
//! closes all three axes.
//!
//! The two halves are one function here because they are one algorithm with four substitutions —
//! which socket is the attach point, which type gate applies, whether the accepted step is added to
//! or subtracted from the gap, and which end's type the `Default` clause reads. Everything else,
//! including the `switch` (see [`Direction`]), is literally the same expression.

use crate::unity::quat::{self, Quat};
use crate::math::seed;
use crate::unity::{v3, Vec3};

use crate::stagekit::dungeon::grid_dump::{GridLink, LinkType, Socket};
use super::{Link, LinkSegment};

/// Which side of the chain is being grown.
///
/// **The `switch` is on `DownType` in both halves.** The upwards half tests
/// `switch (component2.DownType)` even though every other member it reads is the `Up` one — that is
/// in the C# and it is load-bearing, so it is *not* mirrored here.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Direction {
    Down,
    Up,
}

impl Direction {
    fn flip(self) -> Direction {
        match self {
            Direction::Down => Direction::Up,
            Direction::Up => Direction::Down,
        }
    }

    fn socket(self, link: &GridLink) -> Socket {
        match self {
            Direction::Down => link.down,
            Direction::Up => link.up,
        }
    }

    fn kind(self, link: &GridLink) -> LinkType {
        match self {
            Direction::Down => link.down_type,
            Direction::Up => link.up_type,
        }
    }

    /// `vector4 + vector5` growing down, `vector4 - vector11` growing up. Spelled as the two
    /// operations rather than a `* ±1.0` so no sign of a zero can be manufactured on the way.
    fn apply(self, gap: Vec3, step: Vec3) -> Vec3 {
        match self {
            Direction::Down => gap + step,
            Direction::Up => gap - step,
        }
    }
}

/// One candidate the inner loop settled on.
struct Best {
    prefab: usize,
    step: Vec3,
    position: Vec3,
    rotation: Quat,
}

/// `item6.downwards.prevSegment` — the origin until the first segment lands.
fn previous(link: &Link, direction: Direction) -> LinkSegment {
    let side = match direction {
        Direction::Down => &link.downwards,
        Direction::Up => &link.upwards,
    };
    *side.segments.last().unwrap_or(&side.origin)
}

/// The whole of phase 6 for one `PathLink`.
pub(crate) fn grow(link: &mut Link, links: &[usize], components: &[GridLink], seed: &mut u32, radius: f32, transition: f32) {
    let up_socket = link.upwards.origin.link.up;
    let anchor = link.upwards.origin.position
        + link.upwards.origin.rotation.rotate(quat::scale(up_socket.local_position, link.upwards.origin.scale));
    let down_socket = link.downwards.origin.link.down;
    let mut gap = link.downwards.origin.position
        + link.downwards.origin.rotation.rotate(quat::scale(down_socket.local_position, link.downwards.origin.scale))
        - anchor;

    for axes in [v3(0.0, 1.0, 0.0), v3(1.0, 1.0, 1.0)] {
        let (mut up_stalls, mut down_stalls) = (0, 0);
        while gap.magnitude() > 1.0 && (up_stalls < 8 || down_stalls < 8) {
            let relaxed = up_stalls > 2 && down_stalls > 2;
            let very_relaxed = up_stalls > 4 && down_stalls > 4;

            match step(link, Direction::Down, links, components, seed, axes, gap, relaxed, very_relaxed, radius, transition) {
                Some(best) => {
                    gap = Direction::Down.apply(gap, best.step);
                    link.downwards.segments.push(segment(&best, components));
                }
                None => down_stalls += 1,
            }

            // The upwards half only runs on the second pass; on the first, its stall counter simply
            // ticks, which is what lets the vertical-only pass terminate.
            if axes.x > 0.0 || axes.z > 0.0 {
                match step(link, Direction::Up, links, components, seed, axes, gap, relaxed, very_relaxed, radius, transition) {
                    Some(best) => {
                        gap = Direction::Up.apply(gap, best.step);
                        link.upwards.segments.push(segment(&best, components));
                    }
                    None => up_stalls += 1,
                }
            } else {
                up_stalls += 1;
            }
        }
    }
}

fn segment(best: &Best, components: &[GridLink]) -> LinkSegment {
    LinkSegment {
        position: best.position,
        rotation: best.rotation,
        scale: v3(1.0, 1.0, 1.0),
        prefab: Some(best.prefab),
        link: components[best.prefab],
    }
}

/// One candidate sweep over the priority-sorted link array.
///
/// **`SeedRandom.Value` is drawn at the top of every iteration, before any `continue`** — exactly
/// `links.len()` draws per call, whatever the gates do.
#[allow(clippy::too_many_arguments)]
fn step(
    link: &Link,
    direction: Direction,
    links: &[usize],
    components: &[GridLink],
    seed: &mut u32,
    axes: Vec3,
    gap: Vec3,
    relaxed: bool,
    very_relaxed: bool,
    radius: f32,
    transition: f32,
) -> Option<Best> {
    let attach = direction.flip();
    let previous_own = previous(link, direction);
    let socket = direction.socket(&previous_own.link);
    let from = previous_own.position
        + previous_own.rotation.rotate(quat::scale(previous_own.scale, socket.local_position));
    let facing = previous_own.rotation.mul(socket.local_rotation);
    // The far end's facing: `upwards.prevSegment.upSocket` when growing down,
    // `downwards.prevSegment.downSocket` when growing up — i.e. that side's own socket, which is
    // `attach` seen from here.
    let previous_other = previous(link, attach);
    let other_facing =
        previous_other.rotation.mul(attach.socket(&previous_other.link).local_rotation);

    let mut best: Option<Best> = None;
    let mut watermark = i32::MIN;
    let mut accepted_step = v3(0.0, 0.0, 0.0);

    for &index in links {
        let tie_break = seed::value(seed);
        let component = components[index];
        if direction.kind(&previous_own.link) != attach.kind(&component) {
            continue;
        }
        // Always `DownType`, in both halves — see [`Direction`].
        match component.down_type {
            LinkType::Elevator if relaxed || axes.x != 0.0 || axes.z != 0.0 => continue,
            LinkType::Transition if axes.x != 0.0 || axes.z != 0.0 => continue,
            _ => {}
        }
        let priority = if relaxed { 0 } else { component.priority };
        if watermark > priority {
            continue;
        }

        let attach_socket = attach.socket(&component);
        let far_socket = direction.socket(&component);
        let mut pose = facing.mul(attach_socket.local_rotation.inverse());
        let mut far = pose.mul(far_socket.local_rotation);
        if component.rotation > 0 {
            if quat::angle(other_facing, far) > component.rotation as f32 {
                continue;
            }
            let correction = other_facing.mul(far.inverse());
            pose = pose.mul(correction);
            far = far.mul(correction);
        }
        let position = from - pose.rotate(attach_socket.local_position);
        let candidate_step = pose.rotate(far_socket.local_position - attach_socket.local_position);

        let current = direction.apply(gap, accepted_step);
        let proposed = direction.apply(gap, candidate_step);
        let (current_len, proposed_len) = (current.magnitude(), proposed.magnitude());
        let current_axis = quat::scale(current, axes);
        let proposed_axis = quat::scale(proposed, axes);
        let (current_axis_len, proposed_axis_len) =
            (current_axis.magnitude(), proposed_axis.magnitude());

        if nonzero(accepted_step) {
            if current_axis_len < proposed_axis_len
                || (current_axis_len == proposed_axis_len && current_len < proposed_len)
                || (current_axis_len == proposed_axis_len
                    && current_len == proposed_len
                    && tie_break < 0.5)
            {
                continue;
            }
        } else if current_axis_len <= proposed_axis_len {
            continue;
        }

        let worse = |a: f32, b: f32| a - b > 0.01;
        let flips = |a: f32, b: f32, c: f32| a.abs() > 0.01 && b * c < 0.0;
        if worse(proposed_axis.x.abs(), current_axis.x.abs())
            || flips(proposed_axis.x, current.x, proposed.x)
            || worse(proposed_axis.y.abs(), current_axis.y.abs())
            || flips(proposed_axis.y, current.y, proposed.y)
            || worse(proposed_axis.z.abs(), current_axis.z.abs())
            || flips(proposed_axis.z, current.z, proposed.z)
            || (relaxed
                && axes.x == 0.0
                && axes.z == 0.0
                && direction.kind(&component) == LinkType::Default
                && ((proposed.x.abs() > 0.01 && proposed.x.abs() < radius * 2.0 - 0.1)
                    || (proposed.z.abs() > 0.01 && proposed.z.abs() < radius * 2.0 - 0.1)))
        {
            continue;
        }

        // HAZARD: the watermark advances HERE, above the gates below, and again on acceptance. A
        // candidate the next two clauses reject has still raised it, and every later prefab with a
        // lower priority is skipped by `if (watermark > priority) continue`.
        watermark = priority;

        if axes.x == 0.0 && axes.z == 0.0 {
            if !relaxed && proposed.y.abs() < transition - 0.1 {
                continue;
            }
        } else if (!relaxed
            && proposed_axis_len > 0.01
            && (proposed.x.abs() < radius * 2.0 - 0.1 || proposed.z.abs() < radius * 2.0 - 0.1))
            || (!very_relaxed
                && proposed_axis_len > 0.01
                && (proposed.x.abs() < radius - 0.1 || proposed.z.abs() < radius - 0.1))
        {
            continue;
        }

        if !relaxed
            || !(proposed_axis_len < 0.01)
            || !(proposed_len < 0.01)
            || !(quat::angle(other_facing, far) > 10.0)
        {
            accepted_step = candidate_step;
            watermark = priority;
            best = Some(Best { prefab: index, step: candidate_step, position, rotation: pose });
        }
    }

    best.filter(|_| nonzero(accepted_step))
}

/// `vector5 != Vector3.zero` — Unity's squared-distance epsilon, not a bitwise compare.
fn nonzero(v: Vec3) -> bool {
    v.sqr_magnitude() >= 9.999_999_4e-11
}
