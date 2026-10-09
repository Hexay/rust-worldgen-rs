//! `PathList.AdjustTerrainTopology` and `PathList.AdjustTerrainTexture`, for every road, rail and
//! river stage.
//!
//! The two C# bodies walk identical geometry and differ only in the per-cell action, so [`sweep`]
//! is the walk and each caller supplies the action. `GetStartPoint`/`GetEndPoint`/`GetStartTangent`
//! read through `MinIndex`/`MaxIndex`, which are at their defaults here: only the object placers
//! trim, and they `ResetTrims` before returning.

use crate::stagekit::path::{get_radius, sidemark, PathList};
use crate::stagekit::{StageCtx, StageOut};
use crate::terrain::native::RustNative;
use crate::terrain::sample::{coordinate, denormalize, for_each_quad, normalize_y};
use crate::terrain::splatmap::{self, Eval};
use crate::terrain::{Terrain, SPLAT_CHANNELS};
use crate::unity::quat::rot90;
use crate::unity::{self, slerp, v3, Vec3};

/// The walk both `Adjust*` methods share: step one metre along the path, raise a quad from the
/// previous cross-section to this one, and hand every covered cell to `visit` as
/// `(x, z, fade, opacity)`, `fade` being `InverseLerp(radius + OuterPadding, radius - InnerPadding,
/// distance-to-the-tangent-ray)`. The callers combine the two factors differently.
pub(crate) fn sweep(
    terrain: &Terrain,
    res: i32,
    slerp: slerp::Model,
    list: &PathList,
    scale_width_with_length: bool,
    noise: &dyn Fn(f32) -> f32,
    mut visit: impl FnMut(i32, i32, f32, f32),
) {
    let path = &list.path;
    let length = path.length;
    let half_width = list.width * 0.5;
    let (inner, outer) = (list.inner_padding, list.outer_padding);
    let start_point = path.start_point();
    let end_point = path.end_point();

    let side = rot90().rotate(path.start_tangent().xz3d().normalized());
    let mut left = start_point - side * (half_width + outer);
    let mut right = start_point + side * (half_width + outer);

    let limit = length + 1.0;
    let mut distance = 0.0f32;
    while distance < limit {
        let center = match list.spline {
            true => path.get_point_cubic_hermite(distance),
            false => path.get_point(distance),
        };
        let radius =
            get_radius(distance, length, half_width, list.random_scale, scale_width_with_length, noise);

        let mut opacity = 1.0f32;
        if !path.circular {
            let a = (start_point - center).magnitude_2d();
            let b = (end_point - center).magnitude_2d();
            opacity = unity::inverse_lerp(0.0, half_width, unity::min(a, b));
        }

        let tangent = path.get_tangent(distance, slerp);
        let side = rot90().rotate(tangent.xz3d().normalized());
        let ray = Ray::new(center, tangent);
        let next_left = center - side * (radius + outer);
        let next_right = center + side * (radius + outer);
        let yn = normalize_y(terrain, center.y);

        for_each_quad(terrain, res, left, right, next_left, next_right, |x, z| {
            let probe = denormalize(terrain, v3(coordinate(x, res), yn, coordinate(z, res)));
            let value = (probe - ray.closest_point(probe)).magnitude_2d();
            visit(x, z, unity::inverse_lerp(radius + outer, radius - inner, value), opacity);
        });

        left = next_left;
        right = next_right;
        distance += 1.0;
    }
}

/// `UnityEngine.Ray`. The constructor normalises the direction, which is load-bearing: the tangent
/// handed to it is a `Vector3.Slerp` result and only approximately unit.
struct Ray {
    origin: Vec3,
    direction: Vec3,
}

impl Ray {
    fn new(origin: Vec3, direction: Vec3) -> Ray {
        Ray { origin, direction: direction.normalized() }
    }

    /// `RayEx.ClosestPoint` — unclamped, so the cross-section is an infinite line, not a segment.
    fn closest_point(&self, position: Vec3) -> Vec3 {
        self.origin + self.direction * (position - self.origin).dot(self.direction)
    }
}

/// The road and rail topology `Process`, identical bar the list and the bit pair: stamp `kind`,
/// dilate into `side`, then `TerrainMeta.PlacementMap.Reset()` — every cell, unconditionally.
///
/// The paths come from [`StageCtx::paths_of`], never `input_dir`: a trace-free run has no boundary
/// `paths.json`, and an empty read stamps nothing while `chain` still scores it exact.
pub(crate) fn topology_stage(ctx: &StageCtx, kind: &str, srcmask: i32, side: i32) -> Result<StageOut, String> {
    let mut topology = ctx.input.topology.clone();
    let paths = ctx.paths_of(kind)?;
    stamp_topology(ctx, &paths, &mut topology)?;
    let sampler = ctx.input.sampler(slerp::Model::default(), true);
    sidemark::dilate_and_mark(&sampler, &mut topology, ctx.terrain.splat_res, srcmask, side);
    Ok(StageOut {
        topology: Some(topology),
        placement: Some(vec![false; ctx.terrain.splat_len()]),
        ..Default::default()
    })
}

/// `foreach (PathList item in ....AsEnumerable().Reverse()) item.AdjustTerrainTopology();` with
/// `scaleWidthWithLength: false`. The order is immaterial — the stamp is an OR — but it is the game's.
fn stamp_topology(ctx: &StageCtx, paths: &[PathList], topology: &mut [i32]) -> Result<(), String> {
    if paths.is_empty() {
        return Ok(());
    }
    let native = RustNative::load(ctx.dll)?;
    let noise = crate::stagekit::terrain_carve::simplex_unsigned(&native);
    let res = ctx.terrain.splat_res;
    for list in paths.iter().rev() {
        if list.topology == 0 {
            continue;
        }
        sweep(ctx.terrain, res, slerp::Model::default(), list, false, &noise, |x, z, fade, opacity| {
            // `InverseLerp(...) * opacity > 0.3f` — no store before the comparison, so it stays wide.
            if fade as f64 * opacity as f64 > 0.3f32 as f64 {
                topology[(z * res + x) as usize] |= list.topology;
            }
        });
    }
    Ok(())
}

/// `foreach (PathList item in ....Reverse()) item.AdjustTerrainTexture();` over one `PathDump`
/// kind. `Reverse()` matters: later paths overwrite earlier ones at a crossing.
pub(crate) fn paint_texture(ctx: &StageCtx, kind: &str) -> Result<StageOut, String> {
    let res = ctx.terrain.splat_res;
    let expected = SPLAT_CHANNELS * (res * res) as usize;
    if ctx.input.splat.len() != expected {
        return Err(format!("splat is {} bytes, expected {expected}", ctx.input.splat.len()));
    }

    let paths = ctx.paths_of(kind)?;
    let mut splat = ctx.input.splat.clone();
    if paths.is_empty() {
        return Ok(StageOut { splat: Some(splat), ..Default::default() });
    }

    // `GetRadius` bottoms out in `Noise.SimplexUnsigned`, which is native code in RustNative.
    let native = RustNative::load(ctx.dll)?;
    let noise = crate::stagekit::terrain_carve::simplex_unsigned(&native);
    for list in paths.iter().rev() {
        if list.splat == 0 {
            continue;
        }
        let channel = list.splat.trailing_zeros() as usize;
        sweep(ctx.terrain, res, slerp::Model::default(), list, false, &noise, |x, z, fade, opacity| {
            set_splat(&mut splat, res as usize, x as usize, z as usize, channel, fade * opacity);
        });
    }
    Ok(StageOut { splat: Some(splat), ..Default::default() })
}

/// `TerrainSplatMap.SetSplat(int, int, int, float)` — reads `old_val` back out of the quantised byte
/// map on every call, so nothing accumulates in float. See [`crate::terrain::splatmap`].
pub(crate) fn set_splat(splat: &mut [u8], res: usize, x: usize, z: usize, channel: usize, new_val: f32) {
    let old_val = splatmap::byte2float(splat[(channel * res + z) * res + x] as i32);
    splatmap::set_splat(splat, SPLAT_CHANNELS, res, x, z, channel, old_val, new_val, Eval::Mono);
}

#[cfg(test)]
mod tests;
