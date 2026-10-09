//! The `Mountain` subclass of `TerrainPlacement` — `mountain_1` … `mountain_5`.
//!
//! Four differences from `Monument`, none cosmetic:
//!
//! - the footprint is always `extents`, never a radius, and there is no blend map;
//! - the weight is **vertical**, `InverseLerp(originY, originY + Fade, sampledHeight)`, not radial —
//!   so a mountain fades in where it rises above its own origin rather than at a circle's edge;
//! - height blends through `Mathx.SmoothMax` against the existing terrain, so a mountain can only
//!   raise; and splat and biome re-sample the *height* map to compute their weight;
//! - `ApplyAlpha` and `ApplyWater` are empty, and there is no `RemoveExistingTopology`.

use super::apply::{collect, masked_biome, masked_splat, Frame};
use super::maps::Maps;
use crate::formats::bake::placements::Map;
use crate::unity;

/// `position.y + offset.y + heightdata.GetInterpolatedHalf(uv) * size.y`, a `float` local in all
/// three overrides that use it, and the `InverseLerp` weight taken from it.
fn sampled(frame: &Frame, height: &Map, uv: (f32, f32)) -> (f32, f32) {
    let placement = frame.placement;
    let value = (frame.origin.y as f64
        + placement.offset.y as f64
        + height.get_interpolated_half(uv.0, uv.1) as f64 * placement.size.y as f64)
        as f32;
    let top = (frame.origin.y as f64 + placement.fade as f64) as f32;
    (value, unity::inverse_lerp(frame.origin.y, top, value))
}

fn footprint(frame: &Frame) -> [crate::unity::Vec3; 4] {
    frame.corners(frame.placement.extents.x, frame.placement.extents.z)
}

pub(crate) fn height(frame: &Frame, maps: &mut Maps, texture: &Map) {
    let res = maps.height_res();
    let terrain = maps.terrain;
    for (x, z) in collect(terrain, res, footprint(frame)) {
        let uv = frame.uv(frame.local(terrain, res, x, z));
        let (value, weight) = sampled(frame, texture, uv);
        if weight == 0.0 {
            continue;
        }
        let existing = maps.height01(x, z);
        if let Some(trace) = maps.height_trace.as_mut() {
            let half = texture.get_interpolated_half(uv.0, uv.1);
            trace.push([x as f32, z as f32, uv.0, uv.1, half, value, weight, existing]);
        }
        let target = crate::terrain::sample::normalize_y(terrain, value);
        let raised = smooth_max(existing, target, 0.1);
        maps.set_height_opacity(x, z, raised, weight);
    }
}

pub(crate) fn splat(
    frame: &Frame,
    maps: &mut Maps,
    texture: &Map,
    splat0: &Map,
    splat1: &Map,
) {
    let res = maps.side_res();
    let terrain = maps.terrain;
    for (x, z) in collect(terrain, res, footprint(frame)) {
        if frame.placement.auto_cliff_splat {
            maps.cliff_splat(x, z);
        }
        let uv = frame.uv(frame.local(terrain, res, x, z));
        let (_, weight) = sampled(frame, texture, uv);
        if weight == 0.0 {
            continue;
        }
        let (a, b) = masked_splat(frame.placement, splat0, splat1, uv);
        maps.set_splat_raw(x, z, a, b, weight);
    }
}

pub(crate) fn biome(
    frame: &Frame,
    maps: &mut Maps,
    texture: &Map,
    biome: &Map,
) {
    let res = maps.side_res();
    let terrain = maps.terrain;
    for (x, z) in collect(terrain, res, footprint(frame)) {
        let uv = frame.uv(frame.local(terrain, res, x, z));
        let (_, weight) = sampled(frame, texture, uv);
        if weight == 0.0 {
            continue;
        }
        maps.set_biome_raw(x, z, masked_biome(frame.placement, biome, uv), weight);
    }
}

/// `Mountain.ApplyTopology` — the cliff pass runs **first** here, where `Monument` runs it between
/// the remove and the add.
pub(crate) fn topology(frame: &Frame, maps: &mut Maps, texture: &Map) {
    let res = maps.side_res();
    let terrain = maps.terrain;
    for (x, z) in collect(terrain, res, footprint(frame)) {
        if frame.placement.auto_cliff_topology {
            maps.cliff_topology(x, z);
        }
        let uv = frame.uv(frame.local(terrain, res, x, z));
        let sampled = texture.get_interpolated_int(uv.0, uv.1);
        if frame.placement.should_topology(sampled) {
            maps.add_topology(x, z, sampled & frame.placement.topology_mask);
        }
    }
}

/// `Mathx.SmoothMax(a, b, fade)` — `Mathf.SmoothStep(a, b, 0.5f + (b - a) / fade)`. The third
/// argument narrows at `SmoothStep`'s `float` parameter.
fn smooth_max(a: f32, b: f32, fade: f32) -> f32 {
    let t = (0.5 + (b as f64 - a as f64) / fade as f64) as f32;
    unity::smooth_step(a, b, t)
}
