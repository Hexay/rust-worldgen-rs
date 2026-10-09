//! `Apply`'s cell loop, split at the one place the stage touches the layer: [`cast_rays`] reads only
//! the collider, so objects can run it concurrently; [`apply_hits`] then replays the writes serially
//! in object order, which makes a batched stage identical to the serial one by construction.

use super::Report;
use crate::unity::physx::{raycast, Object};
use crate::terrain::sample::{self, coordinate, normalize_y};
use crate::terrain::Terrain;
use crate::unity::{v3, Vec3};

use super::super::trigrid::TriGrid;

/// How [`cast_over`] finds each ray's triangles: `Grid` is the stage's; `Brute` tests all of them,
/// and exists so the grid can be proved identical to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Search {
    Grid,
    #[cfg(test)]
    Brute,
}

/// One object's rays: how many cells its rectangle covers, and the world y of every ray that hit,
/// in row-major cell order.
pub(crate) struct Cast {
    cells: u64,
    hits: Vec<(i32, i32, f32)>,
}

/// `Apply`'s cell loop — the whole of the stage's arithmetic, shared by both object families so
/// there is one spelling of it rather than two that can drift.
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn cast_over(
    terrain: &Terrain,
    mode: raycast::Mode,
    search: Search,
    collider: &Object,
    res: i32,
    min: Vec3,
    max: Vec3,
    height: &mut [i16],
    report: &mut Report,
) {
    let cast = cast_rays(terrain, mode, search, collider, res, min, max, &report.watch);
    apply_hits(terrain, collider, res, &cast, height, report);
}

/// The raycast half of [`cast_over`]. `watch` is [`Report::watch`].
#[allow(clippy::too_many_arguments)]
pub(crate) fn cast_rays(
    terrain: &Terrain,
    mode: raycast::Mode,
    search: Search,
    collider: &Object,
    res: i32,
    min: Vec3,
    max: Vec3,
    watch: &[(i32, i32)],
) -> Cast {
    let x0 = sample::index(sample::normalize_x(terrain, min.x), res);
    let x1 = sample::index(sample::normalize_x(terrain, max.x), res);
    let z0 = sample::index(sample::normalize_z(terrain, min.z), res);
    let z1 = sample::index(sample::normalize_z(terrain, max.z), res);
    // `bounds.size.y`, not the box's local height: the ray is cast in world units from the world
    // AABB's top, so the distance is that AABB's own extent.
    let distance = collider.bounds_size.y;
    let grid = (search == Search::Grid).then(|| TriGrid::build(collider, terrain, res, (x0, x1), (z0, z1)));
    let mut cast = Cast { cells: 0, hits: Vec::new() };

    for i in z0..=z1 {
        let norm_z = coordinate(i, res);
        for j in x0..=x1 {
            let norm_x = coordinate(j, res);
            let origin = v3(
                sample::denormalize_x(terrain, norm_x),
                max.y,
                sample::denormalize_z(terrain, norm_z),
            );
            cast.cells += 1;
            let tris = grid.as_ref().map(|g| g.at(i, j));
            if tris.is_some_and(<[u32]>::is_empty) && !watch.contains(&(i, j)) {
                continue;
            }
            match raycast::cast_mode(collider, origin, v3(0.0, -1.0, 0.0), distance, collider.scale, mode, tris) {
                Some(hit_y) => cast.hits.push((i, j, hit_y)),
                None if watch.contains(&(i, j)) => {
                    let wide = raycast::cast_skew_wide(collider, origin, v3(0.0, -1.0, 0.0), distance, collider.scale);
                    crate::say!(
                        "    watch [{i},{j}] {:24} MISS  (rect x {x0}..{x1} z {z0}..{z1}) f64 {wide:?} top {} dist {distance}",
                        collider.name, max.y
                    );
                }
                None => {}
            }
        }
    }
    cast
}

/// The write half of [`cast_over`]: `if (height > height2) SetHeight`, per hit, in cast order.
pub(crate) fn apply_hits(
    terrain: &Terrain,
    collider: &Object,
    res: i32,
    cast: &Cast,
    height: &mut [i16],
    report: &mut Report,
) {
    report.cells += cast.cells;
    for &(i, j, hit_y) in &cast.hits {
        let at = (i * res + j) as usize;
        let ours = normalize_y(terrain, hit_y);
        let won = ours > crate::math::mathx::short2float(height[at]);
        if report.watch.contains(&(i, j)) {
            narrate(terrain, collider, (i, j), hit_y, ours, height[at], won);
        }
        if won {
            height[at] = crate::math::mathx::float2short_mono(ours);
            report.raised += 1;
        }
    }
}

/// A watched cell's hit: how far it is from storing a DIFFERENT short, in ulps of `ours`.
///
/// The nearer boundary either way, signed — negative means the step below is closer; the step below
/// alone can overstate the gap by orders of magnitude. The absolute figure sits beside it because
/// ulps mislead near a boundary — [[ulps-are-wrong-near-zero]].
fn narrate(terrain: &Terrain, collider: &Object, (i, j): (i32, i32), hit_y: f32, ours: f32, held: i16, won: bool) {
    let scale = crate::math::mathx::FLOAT_2_SHORT as f64;
    let exact = ours as f64 * scale + 0.5;
    let below = (exact.floor() - 0.5) / scale;
    let above = (exact.floor() + 0.5) / scale;
    let gap = [below, above]
        .into_iter()
        .map(|b| ours as f64 - b)
        .min_by(|a, b| a.abs().partial_cmp(&b.abs()).unwrap())
        .unwrap();
    let ulp = (f32::from_bits(ours.to_bits() + 1) - ours) as f64;
    crate::say!(
        "    watch [{i},{j}] {:24} y {hit_y:.9} ({:#010x}) norm {ours:.9} ({:#010x})\n\
         \x20        -> {} against {} {}   exact {exact:.6}  nearest step {:+.3} ulp \
         ({:+.3e} = {:+.3e} m of y)",
        collider.name,
        hit_y.to_bits(),
        ours.to_bits(),
        crate::math::mathx::float2short_mono(ours),
        held,
        if won { "WINS" } else { "loses" },
        gap / ulp,
        gap,
        gap * terrain.extent.y as f64,
    );
}
