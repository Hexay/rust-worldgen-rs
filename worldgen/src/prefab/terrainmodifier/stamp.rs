//! The per-layer writers `apply_one` dispatches to, and the `ApplyFilter` disc they share.

use super::{trace, Maps};
use crate::terrain::splatmap::{byte2float, float2byte, Eval};
use crate::math::mathx::float2short_mono;
use crate::terrain::sample::{self, index};
use crate::terrain::Terrain;
use crate::unity::{self, v2};

/// `TerrainPlacementBlocked.Apply` -> `TerrainPlacementMap.SetBlocked(pos, radius, fade)`.
///
/// The lambda is `if (lerp > 0.5f) dst[z, x] = true` — a bare threshold on the raw filter value,
/// with no `opacity` multiply anywhere. Only ever sets, never clears.
pub(super) fn placement_blocked(maps: &mut Maps, norm_x: f32, norm_z: f32, radius: f32, fade: f32) {
    let res = maps.terrain.splat_res;
    let terrain = maps.terrain;
    let Some(placement) = maps.placement.as_deref_mut() else { return };
    apply_filter(terrain, res, norm_x, norm_z, radius, fade, |x, z, lerp| {
        if lerp > 0.5 {
            placement[(z * res + x) as usize] = true;
        }
    });
}

/// `TerrainCarve.Apply` -> `TerrainAlphaMap.SetAlpha(pos, 0f, opacity, radius, fade)`.
///
/// ```csharp
/// Action<int,int,float> action = delegate(int x, int z, float lerp) {
///     lerp *= opacity;
///     if (lerp > 0f) { SetAlpha(x, z, a, lerp); }
/// };
/// ```
///
/// `lerp *= opacity` is a compound store to a `float` local, so it narrows before the test; the
/// write is `Mathf.Lerp(GetAlpha(x, z), 0f, lerp)` through `Float2Byte`, not a `SmoothStep`.
pub(super) fn carve(maps: &mut Maps, norm_x: f32, norm_z: f32, opacity: f32, radius: f32, fade: f32) {
    let res = maps.terrain.splat_res;
    let terrain = maps.terrain;
    let Some(alpha) = maps.alpha.as_deref_mut() else {
        panic!("TerrainCarve writes the alpha map; this caller passed Maps::alpha = None")
    };
    apply_filter(terrain, res, norm_x, norm_z, radius, fade, |x, z, lerp| {
        let lerp = (lerp as f64 * opacity as f64) as f32;
        if lerp > 0.0 {
            let at = (z * res + x) as usize;
            let blended = unity::lerp(byte2float(alpha[at] as i32), 0.0, lerp);
            alpha[at] = float2byte(blended, Eval::Mono);
        }
    });
}

/// `TerrainHeightSet.RiverFade`, metres.
const TOPOLOGY_FADE: f32 = 8.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum HeightOp {
    Set,
    Raise,
    Lower,
    Add,
}

/// `TerrainMap.ApplyFilter` — the disc rasteriser every radial writer funnels through.
///
/// With `fade == 0` the two radii coincide and the lerp collapses to a hard `< radius` test, which
/// is a different predicate from `InverseLerp(r, r, d)` — the C# branches on it explicitly.
pub(super) fn apply_filter(
    terrain: &Terrain,
    res: i32,
    norm_x: f32,
    norm_z: f32,
    radius: f32,
    fade: f32,
    mut action: impl FnMut(i32, i32, f32),
) {
    let one_over = terrain.one_over_size_x();
    let num = one_over * radius;
    let num2 = one_over * fade;
    let num3 = (res as f64 * (num as f64 - num2 as f64)) as f32;
    let num4 = (res as f64 * num as f64) as f32;
    let num5 = (norm_x as f64 * res as f64) as f32;
    let num6 = (norm_z as f64 * res as f64) as f32;
    let x_min = index(norm_x - num, res);
    let x_max = index(norm_x + num, res);
    let z_min = index(norm_z - num, res);
    let z_max = index(norm_z + num, res);

    for z in z_min..=z_max {
        for x in x_min..=x_max {
            let dx = ((x as f64 + 0.5) - num5 as f64) as f32;
            let dz = ((z as f64 + 0.5) - num6 as f64) as f32;
            let magnitude = v2(dx, dz).magnitude();
            let lerp = if num3 != num4 {
                unity::inverse_lerp(num4, num3, magnitude)
            } else if magnitude < num4 {
                1.0
            } else {
                0.0
            };
            action(x, z, lerp);
        }
    }
}

pub(super) fn topology(maps: &mut Maps, norm_x: f32, norm_z: f32, radius: f32, fade: f32, mask: i32, set: bool) {
    let res = maps.terrain.splat_res;
    stamp_topology(maps.terrain, res, maps.topology, norm_x, norm_z, radius, fade, mask, set);
}

/// The disc both entry points share. `TerrainTopologyAdd` ORs, `TerrainTopologySet` assigns.
#[allow(clippy::too_many_arguments)]
pub(super) fn stamp_topology(
    terrain: &Terrain,
    res: i32,
    topology: &mut [i32],
    norm_x: f32,
    norm_z: f32,
    radius: f32,
    fade: f32,
    mask: i32,
    set: bool,
) {
    apply_filter(terrain, res, norm_x, norm_z, radius, fade, |x, z, lerp| {
        // `(double)lerp > 0.5`, not `> 0.5f` — the comparison is made in double.
        if lerp as f64 > 0.5 {
            let at = (z * res + x) as usize;
            if set {
                topology[at] = mask;
            } else {
                topology[at] |= mask;
            }
        }
    });
}

#[allow(clippy::too_many_arguments)]
pub(super) fn height(
    maps: &mut Maps,
    norm_x: f32,
    norm_z: f32,
    target: f32,
    opacity: f32,
    radius: f32,
    fade: f32,
    op: HeightOp,
    topology_not: i32,
) {
    let res = maps.terrain.height_res;
    let terrain = maps.terrain;
    let height = &mut *maps.height;
    let topology = &maps.topology[..];
    // `TerrainMap.ApplyFilter(..., topologyNot, topologyFade, action)`: the per-cell fade wraps the
    // action only when the mask lies within `radius + topologyFade` (a disc in cells, as ever).
    let faded = topology_not != 0
        && sample::has_topology(terrain, topology, norm_x, norm_z, radius + TOPOLOGY_FADE, topology_not);
    apply_filter(terrain, res, norm_x, norm_z, radius, fade, |x, z, mut lerp| {
        if faded && lerp > 0.0 {
            let (cx, cz) = (sample::coordinate(x, res), sample::coordinate(z, res));
            lerp *= sample::get_topology_fade(terrain, topology, cx, cz, topology_not, TOPOLOGY_FADE);
        }
        if lerp <= 0.0 {
            return;
        }
        let at = (z * res + x) as usize;
        let existing = crate::math::mathx::short2float(height[at]);
        let new = match op {
            // `AddHeight(x, z, lerp * delta)` — the product is a float argument, one narrowing.
            HeightOp::Add => unity::clamp01(existing + (lerp as f64 * opacity as f64) as f32),
            HeightOp::Set => unity::smooth_step(existing, target, lerp * opacity),
            HeightOp::Raise => unity::max(existing, unity::smooth_step(existing, target, lerp * opacity)),
            HeightOp::Lower => unity::min(existing, unity::smooth_step(existing, target, lerp * opacity)),
        };
        trace::record(x, z, op, target, lerp, opacity, radius, existing, new);
        height[at] = float2short_mono(new);
    });
}
