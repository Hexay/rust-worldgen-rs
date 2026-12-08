//! The `Monument` subclass's overrides of `TerrainPlacement` — `Mountain`'s are in
//! [`super::mountain`].
//!
//! Each pass is split in two: the per-cell reads (transform, texture sample, cliff slope) fan out
//! over [`Par`], then the writes replay serially in rasteriser order. Exact because within one pass
//! a cell writes only itself and reads nothing another cell of the same pass writes — the game runs
//! these as `ForEachParallel` for the same reason. The height trace keeps the serial order it
//! records rows in.

use super::apply::{collect, masked_biome, masked_splat, Frame};
use super::maps::{CliffReads, Maps};
use crate::runtime::par::Par;
use crate::formats::bake::placements::Map;
use crate::terrain::sample::{coordinate, index};
use crate::unity;

/// `TerrainTopology` Ocean | Oceanside.
const OCEAN_OR_OCEANSIDE: i32 = 128 | 256;

/// Below this many cells a pool wake costs more than the pass.
const PARALLEL_MIN: usize = 4096;

/// `f` at every cell, in `cells` order.
fn per_cell<T: Send + Default + Clone>(
    par: &Par,
    cells: &[(i32, i32)],
    f: impl Fn(i32, i32) -> T + Send + Sync,
) -> Vec<T> {
    let mut out = vec![T::default(); cells.len()];
    let fill = |base: usize, part: &mut [T]| {
        for (slot, &(x, z)) in part.iter_mut().zip(&cells[base..]) {
            *slot = f(x, z);
        }
    };
    if cells.len() < PARALLEL_MIN {
        fill(0, &mut out);
    } else {
        par.map1(&mut out, 1, fill);
    }
    out
}

/// `Monument.ApplyHeight`. The blend map, when present, replaces both the footprint size and the
/// radial falloff — the stamp becomes a rectangle weighted by the blend map's alpha channel.
pub(crate) fn height(par: &Par, frame: &Frame, maps: &mut Maps, height: &Map, blend: Option<&Map>) {
    let placement = frame.placement;
    let (hx, hz) = match blend {
        Some(_) => (placement.extents.x, placement.extents.z),
        None => (frame.radius, frame.radius),
    };
    let res = maps.height_res();
    let terrain = maps.terrain;
    let cells = collect(terrain, res, frame.corners(hx, hz));
    let serial = Par::new(1);
    let par = if maps.height_trace.is_some() { &serial } else { par };
    let shared = &*maps;
    // `None` for a cell the weight skips; otherwise the trace row, whose last field is the
    // existing height and whose `[6]` is the weight.
    let rows = per_cell(par, &cells, |x, z| -> Option<([f32; 8], f32)> {
        let local = frame.local(terrain, res, x, z);
        let uv = frame.uv(local);
        let mut weight = match blend {
            Some(blend) => blend.get_interpolated_vector(uv.0, uv.1)[3],
            None => frame.radial(local),
        };
        if weight == 0.0 {
            return None;
        }
        // The map's own ten-cell border fade, so a stamp reaching the edge does not cut a cliff.
        let edge = x.min(z).min(res - 1 - x).min(res - 1 - z);
        if edge < 10 {
            weight = (weight as f64
                * unity::smooth_step(0.0, 1.0, unity::inverse_lerp(0.0, 10.0, edge as f32)) as f64)
                as f32;
        }
        if weight == 0.0 {
            return None;
        }
        let half = height.get_interpolated_half(uv.0, uv.1);
        let sampled =
            (frame.origin.y as f64 + placement.offset.y as f64 + half as f64 * placement.size.y as f64)
                as f32;
        let to = crate::terrain::sample::normalize_y(terrain, sampled);
        let existing = shared.height01(x, z);
        let row = [x as f32, z as f32, uv.0, uv.1, half, sampled, weight, existing];
        Some((row, unity::smooth_step(existing, to, weight)))
    });
    for (&(x, z), row) in cells.iter().zip(rows) {
        let Some((row, blended)) = row else { continue };
        if let Some(trace) = maps.height_trace.as_mut() {
            trace.push(row);
        }
        maps.set_height(x, z, blended);
    }
}

pub(crate) fn splat(par: &Par, frame: &Frame, maps: &mut Maps, splat0: &Map, splat1: &Map) {
    let res = maps.side_res();
    let terrain = maps.terrain;
    let cells = collect(terrain, res, frame.corners(frame.radius, frame.radius));
    let cliff = frame.placement.auto_cliff_splat;
    let shared = &*maps;
    let reads = per_cell(par, &cells, |x, z| {
        let slope = if cliff { shared.cliff_slope(x, z) } else { 0.0 };
        let local = frame.local(terrain, res, x, z);
        let weight = frame.radial(local);
        let weights = if weight == 0.0 {
            Default::default()
        } else {
            let (a, mut b) = masked_splat(frame.placement, splat0, splat1, frame.uv(local));
            // 27148878+: no Grass/Forest where Ocean|Oceanside is already painted (point read).
            let (tx, tz) = (index(coordinate(x, res), res), index(coordinate(z, res), res));
            if shared.topology(tx, tz) & OCEAN_OR_OCEANSIDE != 0 {
                (b[0], b[1]) = (0.0, 0.0);
            }
            (a, b)
        };
        (slope, weight, weights)
    });
    for (&(x, z), (slope, weight, (a, b))) in cells.iter().zip(reads) {
        if cliff {
            maps.cliff_splat_from(x, z, slope);
        }
        if weight == 0.0 {
            continue;
        }
        maps.set_splat_raw(x, z, a, b, weight);
    }
}

pub(crate) fn alpha(frame: &Frame, maps: &mut Maps, alpha: &Map) {
    let res = maps.side_res();
    let terrain = maps.terrain;
    for (x, z) in collect(terrain, res, frame.corners(frame.radius, frame.radius)) {
        let local = frame.local(terrain, res, x, z);
        let weight = frame.radial(local);
        if weight == 0.0 {
            continue;
        }
        let uv = frame.uv(local);
        maps.set_alpha(x, z, alpha.get_interpolated_vector(uv.0, uv.1)[3], weight);
    }
}

pub(crate) fn biome(frame: &Frame, maps: &mut Maps, biome: &Map) {
    let res = maps.side_res();
    let terrain = maps.terrain;
    for (x, z) in collect(terrain, res, frame.corners(frame.radius, frame.radius)) {
        let local = frame.local(terrain, res, x, z);
        let weight = frame.radial(local);
        if weight == 0.0 {
            continue;
        }
        let uv = frame.uv(local);
        maps.set_biome_raw(x, z, masked_biome(frame.placement, biome, uv), weight);
    }
}

/// `Monument.ApplyTopology` — the one override with **no radial test**: every cell in the quad is
/// visited and the texture alone decides. `RemoveExistingTopology` runs before the cliff pass, and
/// the add runs after it.
///
/// Only cells inside `extents` are sampled; a cell outside it gets neither the remove nor the add
/// (`Radius` may exceed `extents`):
///
/// ```csharp
/// bool num = vector.x >= 0f - extents.x && vector.x <= extents.x && vector.z >= 0f - extents.z && vector.z <= extents.z;
/// int num2 = 0;
/// if (num)
/// {
///     num2 = topologydata.GetInterpolatedInt((vector.x + extents.x) / size.x, (vector.z + extents.z) / size.z);
/// }
/// ```
pub(crate) fn topology(par: &Par, frame: &Frame, maps: &mut Maps, topology: &Map) {
    let res = maps.side_res();
    let terrain = maps.terrain;
    let placement = frame.placement;
    let cells = collect(terrain, res, frame.corners(frame.radius, frame.radius));
    let cliff = placement.auto_cliff_topology;
    let shared = &*maps;
    let reads = per_cell(par, &cells, |x, z| {
        let local = frame.local(terrain, res, x, z);
        let read = if cliff { shared.cliff_reads(x, z) } else { CliffReads::default() };
        if !inside(local, placement.extents) {
            return (None, read);
        }
        let uv = frame.uv(local);
        (Some(topology.get_interpolated_int(uv.0, uv.1)), read)
    });
    for (&(x, z), (sampled, read)) in cells.iter().zip(reads) {
        let should = sampled.is_some_and(|s| placement.should_topology(s));
        let sampled = sampled.unwrap_or(0);
        if should && placement.remove_existing_topology {
            maps.remove_topology(x, z, placement.topology_mask);
        }
        if cliff {
            maps.cliff_topology_from(x, z, read);
        }
        if should {
            maps.add_topology(x, z, sampled & placement.topology_mask);
        }
    }
}

/// `vector` is a `Vector3` local, so it compares already narrowed.
pub(super) fn inside(v: crate::unity::Vec3, extents: crate::unity::Vec3) -> bool {
    v.x >= -extents.x && v.x <= extents.x && v.z >= -extents.z && v.z <= extents.z
}
