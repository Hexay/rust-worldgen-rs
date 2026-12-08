//! The statistics a filter reads, measured on the walk's state as it stands at a boundary.
//!
//! Definitions are this port's, written to match RustMaps' wording, not checked against its
//! numbers: land is a height cell above sea level (0 m), a biome share is the share of land splat
//! cells whose strongest channel is that biome, an island is a 4-connected land component other
//! than the largest.

use crate::math::mathx::short2float;
use crate::pipeline::Walk;
use crate::terrain::context::Context;
use crate::terrain::BIOME_CHANNELS;

/// Sea level, the y every land/ocean split here uses.
const OCEAN_LEVEL: f32 = 0.0;

fn is_land(state: &Context, short: i16) -> bool {
    state.terrain.position.y + short2float(short) * state.terrain.extent.y > OCEAN_LEVEL
}

/// Percent of height cells above sea level.
pub fn land_percent(state: &Context) -> f64 {
    let land = state.height.iter().filter(|&&h| is_land(state, h)).count();
    100.0 * land as f64 / state.height.len().max(1) as f64
}

/// Percent of land splat cells per biome channel ([`super::catalog::BIOMES`] order). The land mask
/// samples the height cell nearest each splat cell's centre.
pub fn biome_percent(state: &Context) -> [f64; BIOME_CHANNELS] {
    let splat = state.terrain.splat_res as usize;
    let height = state.terrain.height_res as usize;
    let mut counts = [0usize; BIOME_CHANNELS];
    for z in 0..splat {
        let hz = nearest(z, splat, height);
        for x in 0..splat {
            if !is_land(state, state.height[hz * height + nearest(x, splat, height)]) {
                continue;
            }
            counts[strongest(&state.biome, splat, x, z)] += 1;
        }
    }
    let land: usize = counts.iter().sum();
    counts.map(|n| 100.0 * n as f64 / land.max(1) as f64)
}

fn nearest(i: usize, from: usize, to: usize) -> usize {
    (((i as f64 + 0.5) / from as f64) * (to - 1) as f64).round() as usize
}

/// `GetBiomeMaxType`'s channel: ties go to the higher index.
pub(crate) fn strongest(biome: &[u8], res: usize, x: usize, z: usize) -> usize {
    let mut best = (0u8, 0usize);
    for channel in 0..BIOME_CHANNELS {
        let weight = biome[(channel * res + z) * res + x];
        if weight >= best.0 {
            best = (weight, channel);
        }
    }
    best.1
}

/// Land components other than the largest whose area is at least `min_area` square metres.
pub fn islands(state: &Context, min_area: f64) -> usize {
    let res = state.terrain.height_res as usize;
    let cell = (state.terrain.extent.x as f64 / (res - 1) as f64).powi(2);
    let mut seen: Vec<bool> = state.height.iter().map(|&h| !is_land(state, h)).collect();
    let mut sizes = Vec::new();
    let mut stack = Vec::new();
    for start in 0..seen.len() {
        if seen[start] {
            continue;
        }
        seen[start] = true;
        stack.push(start);
        let mut size = 0usize;
        while let Some(i) = stack.pop() {
            size += 1;
            let (x, z) = (i % res, i / res);
            let mut visit = |j: usize| {
                if !seen[j] {
                    seen[j] = true;
                    stack.push(j);
                }
            };
            if x > 0 { visit(i - 1); }
            if x + 1 < res { visit(i + 1); }
            if z > 0 { visit(i - res); }
            if z + 1 < res { visit(i + res); }
        }
        sizes.push(size);
    }
    let Some(largest) = sizes.iter().copied().max() else { return 0 };
    let qualifying = sizes.iter().filter(|&&s| s as f64 * cell >= min_area).count();
    // The largest is the mainland whether or not it clears the bar.
    qualifying - usize::from(largest as f64 * cell >= min_area)
}

/// One placed prefab, named through [`crate::prefab::names`].
pub struct Placed {
    /// Lowercased asset path; `None` when no dump naming the id has been read.
    pub path: Option<String>,
    pub x: f32,
    pub z: f32,
    pub biome: usize,
}

pub fn placed(walk: &Walk) -> Vec<Placed> {
    let state = &walk.state;
    let res = state.terrain.splat_res;
    let cell = |world: f32, origin: f32| {
        (((world - origin) / state.terrain.extent.x) * res as f32).clamp(0.0, (res - 1) as f32) as usize
    };
    walk.prefabs
        .iter()
        .map(|added| Placed {
            path: crate::prefab::names::lookup(added.id),
            x: added.position.x,
            z: added.position.z,
            biome: strongest(&state.biome, res as usize, cell(added.position.x, state.terrain.position.x),
                cell(added.position.z, state.terrain.position.z)),
        })
        .collect()
}
