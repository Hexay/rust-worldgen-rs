//! The two splat writers a `TerrainModifier` can be, and the channel lookup they share.
//!
//! Split from the dispatcher because `RemoveSplat` is the odd one out: it is the only radial writer
//! that moves weight between two named channels instead of rescaling all eight, and the channel it
//! donates to is chosen by the biome under the cell.

use super::{apply_filter, Maps};
use crate::terrain::sample::{coordinate, index, Sampler};
use crate::terrain::splatmap::{self, Eval};
use crate::terrain::SPLAT_CHANNELS;
use crate::unity;

const GRASS: i32 = 16;
const FOREST: i32 = 32;
const OCEAN: i32 = 128;
const OCEANSIDE: i32 = 256;

/// `TerrainSplatSet.Apply` -> `SplatMap.SetSplat(.., topologyNot)`: Grass and Forest skip any cell
/// whose topology (read by point at the splat cell's centre) is Ocean|Oceanside (27148878+).
#[allow(clippy::too_many_arguments)]
pub(super) fn splat_set(maps: &mut Maps, norm_x: f32, norm_z: f32, id: i32, opacity: f32, radius: f32, fade: f32) {
    let Some(channel) = channel_of(id) else { return };
    let topology_not = if id == GRASS || id == FOREST { OCEAN | OCEANSIDE } else { 0 };
    let res = maps.terrain.splat_res;
    let terrain = maps.terrain;
    let topology = &*maps.topology;
    let splat = &mut *maps.splat;
    apply_filter(terrain, res, norm_x, norm_z, radius, fade, |x, z, lerp| {
        if lerp <= 0.0 {
            return;
        }
        if topology_not != 0 {
            let tx = index(coordinate(x, res), res);
            let tz = index(coordinate(z, res), res);
            if topology[(tz * res + tx) as usize] & topology_not != 0 {
                return;
            }
        }
        let at = ((channel as i32 * res + z) * res + x) as usize;
        let old = splatmap::byte2float(splat[at] as i32);
        // Mathf.Lerp has no float local: the whole body evaluates wide and narrows at the return.
        let new = unity::lerp(old, 1.0, (lerp as f64 * opacity as f64) as f32);
        splatmap::set_splat(
            splat,
            SPLAT_CHANNELS,
            res as usize,
            x as usize,
            z as usize,
            channel,
            old,
            new,
            Eval::Mono,
        );
    });
}

/// `RemoveSplat` moves weight from one channel to the biome's own ground channel rather than
/// rescaling: it is the only splat writer that touches exactly two channels and leaves the rest.
#[allow(clippy::too_many_arguments)]
pub(super) fn splat_remove(maps: &mut Maps, norm_x: f32, norm_z: f32, id: i32, opacity: f32, radius: f32, fade: f32) {
    let Some(a_idx) = channel_of(id) else { return };
    let res = maps.terrain.splat_res;
    // Only `biome` and the terrain are read; the rest of the sampler is not reachable from
    // GetBiomeMaxType, and borrowing the real slices here would conflict with the splat write.
    let sampler = Sampler {
        terrain: maps.terrain,
        height: &[],
        topology: &[],
        biome: maps.biome,
        splat: &[],
        placement: None,
        slerp: crate::unity::slerp::Model::default(),
        wide_normals: true,
        disc: Default::default(),
    };
    let b_idx = match sampler.get_biome_max_type_norm(norm_x, norm_z) {
        1 => channel_of(4).unwrap_or(0),
        2 | 4 => channel_of(16).unwrap_or(0),
        8 => channel_of(2).unwrap_or(0),
        _ => 0,
    };
    let terrain = maps.terrain;
    let splat = &mut *maps.splat;
    apply_filter(terrain, res, norm_x, norm_z, radius, fade, |x, z, lerp| {
        if lerp <= 0.0 {
            return;
        }
        let a = ((a_idx as i32 * res + z) * res + x) as usize;
        let b = ((b_idx as i32 * res + z) * res + x) as usize;
        let num = splatmap::byte2float(splat[a] as i32);
        let num2 = splatmap::byte2float(splat[b] as i32);
        let num3 = (lerp as f64 * opacity as f64 * num as f64) as f32;
        splat[a] = splatmap::float2byte(unity::clamp01(num - num3), Eval::Mono);
        splat[b] = splatmap::float2byte(unity::clamp01(num2 + num3), Eval::Mono);
    });
}

/// `TerrainSplat.TypeToIndex` — a single-bit mask to its channel. Anything else throws in-game;
/// here it is a skip, so a malformed dump cannot silently paint channel 0.
pub(super) fn channel_of(id: i32) -> Option<usize> {
    if id > 0 && id & (id - 1) == 0 && (id.trailing_zeros() as usize) < SPLAT_CHANNELS {
        Some(id.trailing_zeros() as usize)
    } else {
        None
    }
}