//! `PathList.AdjustTerrainHeight` — the height writer, as `GenerateRoadTerrain` calls it.
//!
//! The path is walked at 1 m intervals. Each step owns a quad: the previous step's left/right
//! offsets and this step's, each pushed `radius + outerPadding + outerFade` along the rot90'd
//! tangent. Every height cell inside that quad is measured against three consecutive centre-line
//! segments — previous, current, next — and takes the nearest.
//!
//! Two nested fades then decide what the cell becomes:
//!
//! - **opacity**, `InverseLerp(radius + outerPadding + outerFade * fade, radius + outerPadding,
//!   distance)`, is how much of the carve is applied at all: 1 inside `radius + outerPadding`,
//!   falling to 0 at the outer edge. `fade` (the stage's per-pass 1 / 0.5, quartered for rails)
//!   scales only the outer end, so a later pass has a shorter ramp. It is multiplied by an
//!   end-cap opacity that tapers the first and last `Width * 0.5` metres of an open path.
//! - **depth**, `SmoothStep(0, terrainOffset / Size.y, InverseLerp(radius - innerPadding,
//!   radius - innerPadding - innerFade, distance))`, is how far *below* the centre line the cell
//!   is pulled: 0 out at `radius - innerPadding`, and the full offset once past the inner fade.
//!
//! The two never meet in one lerp. The target height is always `NormalizeY(nearest.y) + depth` —
//! the centre line's own height, not the cell's — and `SetHeight(x, z, target, opacity)` blends it
//! against the pre-`Push` height with `Mathf.SmoothStep`, so opacity is a smoothstep weight and
//! not a linear one. That is the whole reason a road bed is flat and its verge is not.
//!
//! This is not [`crate::stagekit::terrain_carve::adjust_terrain_height`] — see the note there. That
//! one takes the fade as a per-cell `Func` and carries the `scaleWidthWithLength` taper the river
//! stages need; this one takes a per-pass scalar and has neither. The two are transcriptions of
//! the same C# from different call sites and have not yet been proven interchangeable.

use crate::stagekit::path::{get_depth, get_radius, PathList};
use crate::math::mathx::float2short_mono;
use crate::runtime::par::Par;
use crate::stagekit::terrain_carve::{closest_point_2d, for_each_quad, step_writes, Write};
use crate::terrain::sample::{coordinate, denormalize, normalize_y};
use crate::terrain::Terrain;
use crate::unity::{self, smooth_step, v3, Vec3};

use crate::unity::quat::rot90;

pub(crate) struct Carve<'a> {
    terrain: &'a Terrain,
    res: i32,
    /// `src` — what every read inside one `AdjustTerrainHeight` sees.
    height: Vec<i16>,
    /// `dst` — the `Push`ed copy the same call writes into, promoted to `height` at `Pop`. Equal to
    /// `height` between calls, so a push needs no copy — see `terrain_carve::HeightMap::push`.
    scratch: Vec<i16>,
    /// Cells this call wrote to `scratch`, the only ones the `Pop` has to fold back.
    dirty: Vec<u32>,
}

/// A `Line`, as the two points the game keeps rather than an origin and a direction.
type Line = (Vec3, Vec3);

impl<'a> Carve<'a> {
    pub(crate) fn new(terrain: &'a Terrain, height: Vec<i16>) -> Self {
        let scratch = height.clone();
        Carve { terrain, res: terrain.height_res, height, scratch, dirty: Vec::new() }
    }

    pub(crate) fn height(&self) -> &[i16] {
        &self.height
    }

    pub(crate) fn into_height(self) -> Vec<i16> {
        self.height
    }

    pub(crate) fn adjust(
        &mut self,
        par: &Par,
        list: &PathList,
        intensity: f32,
        fade: f32,
        noise: &dyn Fn(f32) -> f32,
    ) {
        let path = &list.path;
        let slerp = crate::unity::slerp::Model::default();
        let half = list.width * 0.5;
        let start = path.points[0];
        let end = path.end_point();
        let start_tangent = path.tangents[0];

        let mut side = rot90().rotate(start_tangent.xz3d().normalized());
        let mut previous = start;
        let mut prev_line: Line = (start, start + start_tangent);
        let mut left_prev = start - side * (half + list.outer_padding + list.outer_fade);
        let mut right_prev = start + side * (half + list.outer_padding + list.outer_fade);
        let mut current = previous;
        let mut heading = start_tangent;
        let mut cur_line = prev_line;

        let limit = (path.length as f64 + 1.0) as f32;
        let mut steps: Vec<([Vec3; 4], Cell)> = Vec::new();
        let mut distance = 0.0f32;
        while distance < limit {
            let ahead = distance + 1.0;
            let next_point = if list.spline {
                path.get_point_cubic_hermite(ahead)
            } else {
                path.get_point(ahead)
            };
            let tangent = path.get_tangent(ahead, slerp);
            let next_line: Line = (next_point, next_point + tangent);

            let radius = get_radius(distance, path.length, half, list.random_scale, false, noise);
            let depth = get_depth(distance, list.terrain_offset, list.random_scale, false, noise);
            let offset01 = (depth as f64 * self.one_over_size_y() as f64) as f32;

            let mut opacity = 1.0f32;
            if !path.circular {
                let to_start = (start - current).magnitude_2d();
                let to_end = (end - current).magnitude_2d();
                opacity = unity::inverse_lerp(0.0, half, unity::min(to_start, to_end));
            }

            side = rot90().rotate(heading.xz3d().normalized());
            let reach = radius + list.outer_padding + list.outer_fade;
            let left_cur = current - side * reach;
            let right_cur = current + side * reach;
            let yn = normalize_y(self.terrain, ((current.y as f64 + previous.y as f64) * 0.5) as f32);

            let cell = Cell {
                lines: (prev_line, cur_line, next_line),
                radius,
                offset01,
                intensity,
                opacity,
                fade,
                inner_padding: list.inner_padding,
                outer_padding: list.outer_padding,
                inner_fade: list.inner_fade,
                outer_fade: list.outer_fade,
                yn,
            };
            steps.push(([left_prev, right_prev, left_cur, right_cur], cell));

            previous = current;
            left_prev = left_cur;
            right_prev = right_cur;
            prev_line = cur_line;
            current = next_point;
            heading = tangent;
            cur_line = next_line;
            distance = ahead;
        }

        // Every store reads only `height`, which stays frozen until the fold below — see
        // `terrain_carve::writes`.
        let (terrain, res, height) = (self.terrain, self.res, &self.height);
        let blocks = step_writes(par, &steps, |(corners, cell), out| {
            rasterise(terrain, res, height, *corners, cell, out);
        });
        for &(at, value) in blocks.iter().flatten() {
            self.scratch[at as usize] = value;
            self.dirty.push(at);
        }

        for &at in &self.dirty {
            self.height[at as usize] = self.scratch[at as usize];
        }
        self.dirty.clear();
    }

    fn one_over_size_y(&self) -> f32 {
        1.0 / self.terrain.extent.y
    }
}

/// One step's stores, in raster order.
fn rasterise(terrain: &Terrain, res: i32, height: &[i16], corners: [Vec3; 4], cell: &Cell, out: &mut Vec<Write>) {
    for_each_quad(terrain, res, corners, &mut |x, z| {
        let cx = coordinate(x, res);
        let cz = coordinate(z, res);
        let world = denormalize(terrain, v3(cx, cell.yn, cz));
        let (nearest, value) = cell.nearest(world);

        let outer = ((cell.radius as f64 + cell.outer_padding as f64)
            + cell.outer_fade as f64 * cell.fade as f64) as f32;
        let ramp = unity::inverse_lerp(
            outer,
            (cell.radius as f64 + cell.outer_padding as f64) as f32,
            value,
        );
        let weight = ((cell.intensity as f64 * cell.opacity as f64) * ramp as f64) as f32;
        if !(weight > 0.0) {
            return;
        }

        let t = unity::inverse_lerp(
            (cell.radius as f64 - cell.inner_padding as f64) as f32,
            ((cell.radius as f64 - cell.inner_padding as f64) - cell.inner_fade as f64) as f32,
            value,
        );
        let target = (normalize_y(terrain, nearest.y) as f64
            + smooth_step(0.0, cell.offset01, t) as f64) as f32;

        let at = (z * res + x) as usize;
        let stored =
            float2short_mono(smooth_step(crate::math::mathx::short2float(height[at]), target, weight));
        out.push((at as u32, stored));
    });
}

/// Everything the per-cell body reads that does not depend on the cell itself.
struct Cell {
    lines: (Line, Line, Line),
    radius: f32,
    offset01: f32,
    intensity: f32,
    opacity: f32,
    fade: f32,
    inner_padding: f32,
    outer_padding: f32,
    inner_fade: f32,
    outer_fade: f32,
    yn: f32,
}

impl Cell {
    /// The nearest of the three segments, with the game's tie-breaking: the current segment wins
    /// unless both neighbours beat it, and then the previous one takes any remaining tie.
    fn nearest(&self, world: Vec3) -> (Vec3, f32) {
        let (previous, current, next) = self.lines;
        let on_previous = closest_point_2d(previous.0, previous.1, world);
        let on_current = closest_point_2d(current.0, current.1, world);
        let on_next = closest_point_2d(next.0, next.1, world);
        let to_previous = (world - on_previous).magnitude_2d();
        let to_current = (world - on_current).magnitude_2d();
        let to_next = (world - on_next).magnitude_2d();

        if !(to_current <= to_previous) || !(to_current <= to_next) {
            if to_previous <= to_next {
                return (on_previous, to_previous);
            }
            return (on_next, to_next);
        }
        (on_current, to_current)
    }
}
