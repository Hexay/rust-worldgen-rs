//! `GenerateRiverLayout` — stage 22 (23 at size 4500), the first layout stage.
//!
//! Alone among the seven layout stages it needs neither monuments nor the seed: it is a pure
//! function of the height, topology and biome maps. Its `Process(uint seed)` never reads its
//! argument.
//!
//! Rivers are grown, not planned. Each of four diagonal reflections of a coarse scan grid seeds a
//! walker that follows the downhill normal in 4 m steps for at most 5000 of them, and the walk is
//! kept only if it reaches ocean topology with at least 62 recorded nodes.

use crate::stagekit::path::{get_radius, PathInterpolator, PathList};
use crate::terrain::sample::Sampler;
use crate::unity::{self, v3, Vec2, Vec3, UP};

mod prune;
pub(crate) mod stage;
mod tallies;

use prune::{prune, too_close_2d};
use tallies::tally;
pub use tallies::{tally_delta, tally_snapshot, TALLY};

const STEP: f32 = 4.0;
const MAX_STEPS: i32 = 5000;
const MIN_NODES: usize = 62;

/// The walk aborts on any of these, and completes on `OCEAN`. `3742724` is the union of the
/// topologies a river may not cross; both are the game's literals.
const BLOCKING: i32 = 3742724;
const OCEAN: i32 = 128;

/// Minimum separation between rivers, squared: 520 m between distinct paths, 130 m from a walk to
/// its own earlier segments. Both are the game's literals — `270400f` and `16900f`. The river
/// separation is build-dependent (older builds used 260 m); `verify.ps1`'s river row scores the walk,
/// not the finished path set, so it will not catch a change here.
pub(crate) const RIVER_SPACING_SQR: f32 = 270400.0;
const SELF_SPACING_SQR: f32 = 16900.0;

pub struct Output {
    pub rivers: Vec<PathList>,
    /// Every walk that reached ocean, in scan order, before sorting and pruning: `(start, nodes)`.
    /// The final paths keep their raw start point through Smoothen and Resample, so a game river
    /// missing from here is a walk that failed rather than a candidate that lost.
    pub candidates: Vec<(Vec3, usize)>,
}

pub fn generate(sampler: &Sampler, noise: &dyn Fn(f32) -> f32) -> Output {
    let terrain = sampler.terrain;
    let max = terrain.position.z + terrain.extent.z;
    let center = terrain.position.z + terrain.extent.z * 0.5;

    let mut rivers: Vec<PathList> = Vec::new();
    let quadrants = [(-1.0, -1.0), (-1.0, 1.0), (1.0, -1.0), (1.0, 1.0)];

    // The scan is over one quadrant reflected four ways, so `z`/`x` are magnitudes, not coordinates.
    let mut z = center + 250.0;
    while z < max - 750.0 {
        let mut x = center + 250.0;
        while x < max - 750.0 {
            for (sign_x, sign_z) in quadrants {
                if let Some(river) = walk(
                    sampler,
                    noise,
                    v3(sign_x * x, 0.0, sign_z * z),
                    &rivers,
                    rivers.len(),
                    &mut |_, _| {},
                ) {
                    rivers.push(river);
                }
            }
            x += 5.0;
        }
        z += 5.0;
    }

    let candidates =
        rivers.iter().map(|r| (r.path.points[0], r.path.points.len())).collect::<Vec<_>>();

    rivers.sort_by_key(|r| std::cmp::Reverse(r.path.points.len()));
    prune(sampler, &mut rivers);

    for (index, river) in rivers.iter_mut().enumerate() {
        river.name = format!("River {index}");
        finalize(river);
    }

    Output { rivers, candidates }
}

pub(crate) fn finalize(river: &mut PathList) {
    river.path.smoothen(4, v3(1.0, 0.0, 1.0));
    river.path.smoothen(8, v3(0.0, 1.0, 0.0));
    river.path.resample(7.5);
    river.path.recalculate_tangents();
}

/// One walk in isolation, for diffing against a known-good river without the candidate ordering
/// and pruning in the way.
pub fn walk_from(sampler: &Sampler, noise: &dyn Fn(f32) -> f32, start: Vec3) -> Option<PathList> {
    let mut river = walk(sampler, noise, v3(start.x, 0.0, start.z), &[], 0, &mut |_, _| {})?;
    finalize(&mut river);
    Some(river)
}

/// Every position the walk hands to `GetHeight`, in order — the same sequence the probe's
/// `heights.bin` records, so a walk can be diffed against the game step by step rather than only
/// after Smoothen and Resample have blurred it.
pub fn walk_positions(sampler: &Sampler, noise: &dyn Fn(f32) -> f32, start: Vec3) -> Vec<Vec3> {
    walk_steps(sampler, noise, start).into_iter().map(|(p, _)| p).collect()
}

/// Each recorded position together with the unit step that produced it, so the direction the game
/// must have used can be solved for rather than guessed at.
pub fn walk_steps(
    sampler: &Sampler,
    noise: &dyn Fn(f32) -> f32,
    start: Vec3,
) -> Vec<(Vec3, Vec2)> {
    let mut seen = Vec::new();
    walk(sampler, noise, v3(start.x, 0.0, start.z), &[], 0, &mut |p, d| seen.push((p, d)));
    seen
}

fn walk(
    sampler: &Sampler,
    noise: &dyn Fn(f32) -> f32,
    start: Vec3,
    rivers: &[PathList],
    number: usize,
    probe: &mut dyn FnMut(Vec3, Vec2),
) -> Option<PathList> {
    let mut position = start;
    probe(position, Vec2::default());
    position.y = sampler.get_height(position);
    let mut reference = position.y;
    if position.y <= 15.0 {
        tally(0);
        return None;
    }

    let mut normal = sampler.get_normal(position);
    if normal.y <= 0.01 || normal.y >= 0.99 {
        tally(1);
        return None;
    }
    tally(2);

    if rivers.iter().any(|river| {
        river.path.points.iter().any(|node| too_close_2d(position, *node))
    }) {
        return None;
    }

    let mut heading: Vec2 = normal.xz2d().normalized();
    let mut slope = UP.angle(normal);
    let mut nodes: Vec<Vec3> = vec![position];
    let mut ocean_steps = 0;

    for step in 0..MAX_STEPS {
        let distance = (step * 4) as f32;

        // The meander: a sine sweep about the downhill heading, its amplitude dying off as the
        // terrain steepens. The rotation is NOT written back — `heading` only ever turns by the
        // 2.5% lerp toward the local normal at the bottom of the loop.
        // `Rotate` takes a `float`, so this whole product narrows once at the call rather than
        // after each multiply — three factors, two of which are function returns that have already
        // narrowed.
        let turn = (unity::sin((distance as f64 * unity::DEG_2_RAD as f64 * 0.5) as f32) as f64
            * unity::inverse_lerp(30.0, 10.0, slope) as f64
            * 60.0) as f32;
        let step_direction = heading.rotate(turn);
        position.x += step_direction.x * STEP;
        position.z += step_direction.y * STEP;

        // Self-intersection, ignoring the last ten nodes so a normal curve does not trip it.
        if nodes.len() > 10
            && (0..nodes.len() - 10).any(|i| {
                let closest = unity::closest_point_on_line(nodes[i], nodes[i + 1], position);
                (position - closest).sqr_magnitude_2d() < SELF_SPACING_SQR
            })
        {
            { tally(3); break; }
        }

        probe(position, step_direction);
        let height = sampler.get_height(position);
        if height > reference + 32.0 {
            { tally(4); break; }
        }

        // Sink toward the lower of the two, and harder the closer to sea level.
        let floor = unity::min(height, reference);
        let sink = unity::lerp(0.15, 0.95, unity::inverse_lerp(10.0, 0.0, floor));
        position.y = unity::lerp(position.y, floor, sink);

        let radius = get_radius(distance, 0.0, 4.0, 0.75, true, noise);
        let travelled_radius = get_radius(distance, distance, 4.0, 0.75, true, noise);
        let ocean_allowance = unity::round_to_int(travelled_radius / 4.0);

        let forward = v3(step_direction.x, 0.0, step_direction.y);
        let near = forward * (radius * 1.5);
        let far = forward * (travelled_radius + 1.0 + 64.0);
        let side = crate::unity::quat::rot90().rotate(forward);
        let near_side = side * (radius * 1.5);
        let far_side = side * (travelled_radius + 1.0 + 64.0);

        let around = sampler.get_topology_radius(position, radius + 1.0 + 64.0);
        if (around & BLOCKING) != 0 {
            tally(5);
            break;
        }

        // Ocean only counts when every probe agrees, so a single ocean cell cannot end a river.
        let surrounded = sampler.get_topology(position)
            & sampler.get_topology(position - near)
            & sampler.get_topology(position + near)
            & sampler.get_topology(position + far)
            & sampler.get_topology(position - near_side)
            & sampler.get_topology(position - far_side)
            & sampler.get_topology(position + near_side)
            & sampler.get_topology(position + far_side);

        if (surrounded & OCEAN) != 0 {
            nodes.push(position);
            tally(if nodes.len() >= MIN_NODES { 6 } else { 7 });
            return (nodes.len() >= MIN_NODES).then(|| river(number, nodes));
        }

        if (sampler.get_topology(position) & OCEAN) != 0 || position.y < 0.0 {
            ocean_steps += 1;
            if ocean_steps > ocean_allowance {
                { tally(8); break; }
            }
        } else if ocean_steps > 0 {
            { tally(9); break; }
        }

        if step % 4 == 0 {
            nodes.push(position);
        }

        normal = sampler.get_normal(position);
        slope = UP.angle(normal);
        heading = heading.lerp(normal.xz2d().normalized(), 0.025).normalized();
        reference = floor;
    }

    None
}

fn river(number: usize, nodes: Vec<Vec3>) -> PathList {
    PathList {
        name: format!("River {number}"),
        path: PathInterpolator::new(nodes),
        spline: true,
        start: true,
        end: true,
        width: 8.0,
        inner_padding: 1.0,
        outer_padding: 1.0,
        inner_fade: 16.0,
        outer_fade: 64.0,
        random_scale: 0.75,
        mesh_offset: -0.5,
        terrain_offset: -1.5,
        splat: 128,
        topology: 16384,
        hierarchy: 0,
    }
}

#[cfg(test)]
mod tests;
