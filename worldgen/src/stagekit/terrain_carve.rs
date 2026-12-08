//! `PathList.AdjustTerrainHeight` and the height map it writes through.
//!
//! Shared by the four stages that carve terrain along a path: River, Rail, Road and Powerline
//! Terrain.
//!
//! The carve marches the path in 1 m steps. Each step rasterises the quad between the previous
//! step's cross-section and this one's, and for every height-map cell inside it:
//!
//! 1. the cell's distance to the nearest of the previous, current and next path segments,
//!    measured in XZ only, becomes `value`;
//! 2. the **outer** fade `InverseLerp(radius + outerPadding + outerFade * fade, radius +
//!    outerPadding, value)` turns that distance into an opacity — 0 at the outer lip, 1 once inside
//!    `radius + outerPadding`;
//! 3. the **inner** fade `InverseLerp(radius - innerPadding, radius - innerPadding - innerFade,
//!    value)` turns it into a depth weight, run through `SmoothStep(0, depth01, t)` so the channel
//!    floor is flat and its walls are S-curved;
//! 4. the target height is the nearest path point's own normalised y plus that depth, and
//!    `SetHeight` blends it over the cell with `SmoothStep(existing, target, opacity)`.
//!
//! Both fades therefore key off the *same* distance, and both are keyed off `radius`, which rides
//! `Noise.SimplexUnsigned` along the path — the channel wanders in width and depth together.
//!
//! `Push`/`Pop` is what makes the carve idempotent within one path: reads come from `src`, writes
//! go to `dst`, and only `Pop` folds one into the other. Two paths in the same loop therefore see
//! each other, but two overlapping cells of one path do not — which is also what lets one path's
//! steps be rasterised concurrently; see [`writes`].
//!
//! ## Why this does not use [`crate::terrain::sample::for_each_quad`]
//!
//! It is the same rasteriser, but over the **height** map. `sample::index` spells
//! `(int)(normalized * res)` narrow, which is only equal to the C#'s wide product because every
//! `res` it sees is a power of two (`splat_res` is `next_pow2`). `height_res` is not — it is
//! `size / 2 + 1` — so the wide spelling is mandatory here and the two rasterisers cannot be merged
//! without carrying the resolution's parity through them.

mod height_map;
mod raster;
mod writes;

pub(crate) use height_map::{sampler, HeightMap};
pub(crate) use raster::for_each_quad;
pub(crate) use writes::{step_writes, Write};

use height_map::blended;

use crate::runtime::par::Par;
use crate::stagekit::path::{get_depth, get_radius, PathList};
use crate::terrain::sample::{coordinate, denormalize, normalize_y};
use crate::unity::slerp;
use crate::terrain::Terrain;
use crate::unity::{self, inverse_lerp, lerp, smooth_step, v3, Vec3};

/// A sum the C# spells as one expression and hands straight to a `float` parameter — so it rounds
/// once, at the end, not after every term.
fn sum3(a: f32, b: f32, c: f32) -> f32 {
    (a as f64 + b as f64 + c as f64) as f32
}

/// `Line.ClosestPoint2D` — the projection runs in XZ but the step back onto the segment is taken
/// along the full 3D direction, rescaled by `magnitude / magnitude2D` so the clamp still measures
/// ground distance.
pub(crate) fn closest_point_2d(point0: Vec3, point1: Vec3, position: Vec3) -> Vec3 {
    let along = point1 - point0;
    let magnitude = along.magnitude();
    if magnitude < 0.001 {
        return point0;
    }
    let flat = along.magnitude_2d();
    let direction = along / magnitude;
    let travelled =
        unity::clamp((position.xz3d() - point0.xz3d()).dot(direction.xz3d()), 0.0, flat);
    point0 + direction * ((travelled as f64 * (magnitude as f64 / flat as f64)) as f32)
}

type Line = (Vec3, Vec3);

/// One 1 m step of the march: its quad and everything the per-cell body reads besides the cell.
struct Step {
    corners: [Vec3; 4],
    /// Previous, current and next centre-line segments.
    lines: [Line; 3],
    yn: f32,
    opacity: f32,
    wide_radius: f64,
    inner: f32,
    inner_end: f32,
    outer: f32,
    offset01: f32,
}

/// `PathList.AdjustTerrainHeight(Func, Func, bool)`, between the caller's `Push` and `Pop`.
///
/// The march runs first and serially (it calls the native noise); the cells are then rasterised
/// per block of steps and stored in step order — see [`writes`].
#[allow(clippy::too_many_arguments)]
pub(crate) fn adjust_terrain_height(
    map: &mut HeightMap,
    par: &Par,
    list: &PathList,
    intensity: &(dyn Fn(f32, f32) -> f32 + Sync),
    fade: &(dyn Fn(f32, f32) -> f32 + Sync),
    scale_width_with_length: bool,
    noise: &dyn Fn(f32) -> f32,
    slerp: slerp::Model,
) {
    carve(map, par, list, intensity, fade, scale_width_with_length, noise, slerp, false);
}

/// `AdjustTerrainHeight(…, scaleWidthWithLength: false, raiseOnly: true)` (build 27148878+):
/// `RaiseHeight` in place of `SetHeight` — see [`HeightMap::store_raise`].
pub(crate) fn raise_terrain_height(
    map: &mut HeightMap,
    par: &Par,
    list: &PathList,
    intensity: &(dyn Fn(f32, f32) -> f32 + Sync),
    fade: &(dyn Fn(f32, f32) -> f32 + Sync),
    noise: &dyn Fn(f32) -> f32,
    slerp: slerp::Model,
) {
    carve(map, par, list, intensity, fade, false, noise, slerp, true);
}

#[allow(clippy::too_many_arguments)]
fn carve(
    map: &mut HeightMap,
    par: &Par,
    list: &PathList,
    intensity: &(dyn Fn(f32, f32) -> f32 + Sync),
    fade: &(dyn Fn(f32, f32) -> f32 + Sync),
    scale_width_with_length: bool,
    noise: &dyn Fn(f32) -> f32,
    slerp: slerp::Model,
    raise_only: bool,
) {
    let steps = march(map.terrain, list, scale_width_with_length, noise, slerp);
    let (terrain, res, src) = (map.terrain, map.res, map.height());
    let (outer_padding, outer_fade) = (list.outer_padding as f64, list.outer_fade as f64);

    let blocks = step_writes(par, &steps, |step, out| {
        let [previous_line, current_line, next_line] = step.lines;
        for_each_quad(terrain, res, step.corners, &mut |x, z| {
            let xn = coordinate(x, res);
            let zn = coordinate(z, res);
            let world = denormalize(terrain, v3(xn, step.yn, zn));

            let on_previous = closest_point_2d(previous_line.0, previous_line.1, world);
            let on_current = closest_point_2d(current_line.0, current_line.1, world);
            let on_next = closest_point_2d(next_line.0, next_line.1, world);
            let to_previous = (world - on_previous).magnitude_2d();
            let to_current = (world - on_current).magnitude_2d();
            let to_next = (world - on_next).magnitude_2d();

            let (mut value, mut nearest) = (to_current, on_current);
            if !(to_current <= to_previous) || !(to_current <= to_next) {
                if to_previous <= to_next {
                    value = to_previous;
                    nearest = on_previous;
                } else {
                    value = to_next;
                    nearest = on_next;
                }
            }

            let lip = (step.wide_radius + outer_padding + outer_fade * fade(xn, zn) as f64) as f32;
            let falloff = inverse_lerp(lip, step.outer, value);
            let blend = ((intensity(xn, zn) as f64 * step.opacity as f64) * falloff as f64) as f32;
            if blend > 0.0 {
                let t = inverse_lerp(step.inner, step.inner_end, value);
                let target = normalize_y(terrain, nearest.y) + smooth_step(0.0, step.offset01, t);
                let at = (z * res + x) as usize;
                out.push((at as u32, blended(src, at, target, blend)));
            }
        });
    });
    for block in &blocks {
        if raise_only {
            map.store_raise(block);
        } else {
            map.store(block);
        }
    }
}

/// The path walked in 1 m steps — every value that does not depend on the cell.
fn march(
    terrain: &Terrain,
    list: &PathList,
    scale_width_with_length: bool,
    noise: &dyn Fn(f32) -> f32,
    slerp: slerp::Model,
) -> Vec<Step> {
    let path = &list.path;
    let step = 1.0f32;
    let half_width = list.width * 0.5;

    let start_point = path.start_point();
    let end_point = path.end_point();
    let start_tangent = path.start_tangent();
    let side = crate::unity::quat::rot90().rotate(start_tangent.xz3d().normalized());

    let reach = sum3(half_width, list.outer_padding, list.outer_fade);
    // `vector2`/`vector5` are the previous and current path samples; `vector3`/`vector4` the
    // previous cross-section, `vector6`/`vector7` the current one.
    let mut previous = start_point;
    let mut previous_line = (start_point, start_point + start_tangent * step);
    let mut previous_left = start_point - side * reach;
    let mut previous_right = start_point + side * reach;
    let mut current = previous;
    let mut current_tangent = start_tangent;
    let mut current_line = previous_line;

    let length = path.length;
    let limit = length + step;
    let mut steps = Vec::new();
    let mut d = 0.0f32;
    while d < limit {
        let next = if list.spline {
            path.get_point_cubic_hermite(d + step)
        } else {
            path.get_point(d + step)
        };
        let tangent = path.get_tangent(d + step, slerp);
        let next_line = (next, next + tangent * step);

        let radius =
            get_radius(d, length, half_width, list.random_scale, scale_width_with_length, noise);
        let depth =
            get_depth(d, list.terrain_offset, list.random_scale, scale_width_with_length, noise);
        let offset01 = depth * (1.0f32 / terrain.extent.y);

        // The ends taper off over half a width, so a path does not end in a cliff.
        let opacity = if path.circular {
            1.0
        } else {
            let to_start = (start_point - current).magnitude_2d();
            let to_end = (end_point - current).magnitude_2d();
            inverse_lerp(0.0, half_width, unity::min(to_start, to_end))
        };

        let side = crate::unity::quat::rot90().rotate(current_tangent.xz3d().normalized());
        let reach = sum3(radius, list.outer_padding, list.outer_fade);
        let current_left = current - side * reach;
        let current_right = current + side * reach;
        let yn = normalize_y(terrain, (current.y + previous.y) * 0.5);

        let taper = if scale_width_with_length { lerp(0.3, 1.0, d / 1000.0) } else { 1.0 };
        // One narrowing per `Mathf` argument, not one per term: the products stay wide inside the
        // sums the way Mono evaluates them.
        let (wide_radius, wide_taper) = (radius as f64, taper as f64);
        let inner = (wide_radius - list.inner_padding as f64 * wide_taper) as f32;
        let inner_end = (wide_radius
            - list.inner_padding as f64 * wide_taper
            - list.inner_fade as f64 * wide_taper) as f32;
        let outer = (wide_radius + list.outer_padding as f64) as f32;

        steps.push(Step {
            corners: [previous_left, previous_right, current_left, current_right],
            lines: [previous_line, current_line, next_line],
            yn,
            opacity,
            wide_radius,
            inner,
            inner_end,
            outer,
            offset01,
        });

        previous = current;
        previous_left = current_left;
        previous_right = current_right;
        previous_line = current_line;
        current = next;
        current_tangent = tangent;
        current_line = next_line;
        d += step;
    }
    steps
}

/// `Noise.SimplexUnsigned` over the game's own `snoise1_32`.
pub(crate) fn simplex_unsigned(native: &crate::terrain::native::RustNative) -> impl Fn(f32) -> f32 + '_ {
    // SAFETY: `simplex1d` is `snoise1_32` as `RustNative::load` resolved it (signature: the SAFETY
    // note there); it takes and returns an `f32` by value, so there is no pointer to keep valid.
    move |x: f32| unsafe { (native.simplex1d)(x) } * 0.5 + 1.0
}

/// `WaterLevel.RaycastWaterColliders` with no colliders in the scene: `WaterSystem.OceanLevel`.
///
/// Offline there is no `Physics.Raycast`, and the only collider that could answer differently is a
/// river mesh from `GenerateRiverMeshes` (order 31, layer 4). Callers count the cells that take
/// this branch so a wrong assumption shows up as a number rather than as a silent miss.
pub(crate) const OCEAN_LEVEL: f32 = 0.0;
