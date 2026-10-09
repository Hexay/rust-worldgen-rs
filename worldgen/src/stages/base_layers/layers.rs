//! Stages 1–4 of the pipeline: height → biome → topology → splat.
//!
//! Each native call reads the maps produced before it, so the order is load-bearing. Stage seeds
//! are `worldSeed + stageIndex` over the scene's stage list (docs/spec/PORT-SPEC.md §3); the indices below
//! are build 286's and must be re-checked against `stages.json` after a Facepunch update.

use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::runtime::config::WorldConfig;
use crate::terrain::maps::Maps;
use crate::terrain::native::RustNative;
use crate::terrain::{Terrain, BIOME_CHANNELS, SPLAT_CHANNELS};

pub(crate) const STAGE_HEIGHT: u32 = 1;
pub(crate) const STAGE_BIOME: u32 = 2;
pub(crate) const STAGE_TOPOLOGY: u32 = 3;
pub(crate) const STAGE_SPLAT: u32 = 4;

/// Held across every generator call: `RustNative` keeps process state (see `base_layers`).
static NATIVE: Mutex<()> = Mutex::new(());

fn one_at_a_time() -> MutexGuard<'static, ()> {
    NATIVE.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn run(
    native: &RustNative,
    terrain: &Terrain,
    world_seed: u32,
    loot_angle: f32,
    biome_angle: f32,
    config: &WorldConfig,
) -> Maps {
    let height = height(native, terrain, world_seed, loot_angle, biome_angle, config);
    let biome = biome(native, terrain, world_seed, loot_angle, biome_angle, config, &height);
    let topology =
        topology(native, terrain, world_seed, loot_angle, biome_angle, config, &height, &biome);
    let splat = splat(native, terrain, world_seed, loot_angle, biome_angle, &height, &biome,
        &topology);
    Maps { height, biome, topology, splat }
}

/// The four generators as separate calls, so a stage runner can score one of them against its own
/// captured boundary instead of re-deriving the maps before it. Each reads the maps produced
/// earlier — the argument lists are the dependency graph.
pub(crate) fn height(
    native: &RustNative,
    terrain: &Terrain,
    world_seed: u32,
    loot_angle: f32,
    biome_angle: f32,
    config: &WorldConfig,
) -> Vec<i16> {
    let mut map = vec![0; terrain.height_len()];
    let _guard = one_at_a_time();
    // SAFETY: `map` is the `height_res²` shorts the export fills at this `res`; the guard keeps
    // every other generator call out of the library.
    unsafe {
        (native.generate_height)(
            map.as_mut_ptr(),
            terrain.height_res,
            terrain.position,
            terrain.extent,
            world_seed + STAGE_HEIGHT,
            loot_angle,
            config.tier0,
            config.tier1,
            config.tier2,
            biome_angle,
            config.biome_arid,
            config.biome_temperate,
            config.biome_tundra,
            config.biome_arctic,
        );
    }
    map
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn biome(
    native: &RustNative,
    terrain: &Terrain,
    world_seed: u32,
    loot_angle: f32,
    biome_angle: f32,
    config: &WorldConfig,
    height: &[i16],
) -> Vec<u8> {
    let mut map = vec![0; terrain.splat_len() * BIOME_CHANNELS];
    assert_eq!(height.len(), terrain.height_len(), "height map is not height_res²");
    let _guard = one_at_a_time();
    // SAFETY: `map` is sized for `splat_res` and `height` for `height_res`, the resolutions passed
    // beside them; the guard as in `height`.
    unsafe {
        (native.generate_biome)(
            map.as_mut_ptr(),
            terrain.splat_res,
            terrain.position,
            terrain.extent,
            world_seed + STAGE_BIOME,
            loot_angle,
            config.tier0,
            config.tier1,
            config.tier2,
            biome_angle,
            config.biome_arid,
            config.biome_temperate,
            config.biome_tundra,
            config.biome_arctic,
            config.biome_jungle,
            height.as_ptr(),
            terrain.height_res,
        );
    }
    map
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn topology(
    native: &RustNative,
    terrain: &Terrain,
    world_seed: u32,
    loot_angle: f32,
    biome_angle: f32,
    config: &WorldConfig,
    height: &[i16],
    biome: &[u8],
) -> Vec<i32> {
    let mut map = vec![0; terrain.splat_len()];
    assert_eq!(height.len(), terrain.height_len(), "height map is not height_res²");
    assert_eq!(biome.len(), terrain.splat_len() * BIOME_CHANNELS, "biome map is not splat_res² channels");
    let _guard = one_at_a_time();
    // SAFETY: as `biome`, with the biome map checked against `splat_res` too.
    unsafe {
        (native.generate_topology)(
            map.as_mut_ptr(),
            terrain.splat_res,
            terrain.position,
            terrain.extent,
            world_seed + STAGE_TOPOLOGY,
            loot_angle,
            config.tier0,
            config.tier1,
            config.tier2,
            biome_angle,
            config.biome_arid,
            config.biome_temperate,
            config.biome_tundra,
            config.biome_arctic,
            height.as_ptr(),
            terrain.height_res,
            biome.as_ptr(),
            terrain.splat_res,
        );
    }
    map
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn splat(
    native: &RustNative,
    terrain: &Terrain,
    world_seed: u32,
    loot_angle: f32,
    biome_angle: f32,
    height: &[i16],
    biome: &[u8],
    topology: &[i32],
) -> Vec<u8> {
    let mut map = vec![0; terrain.splat_len() * SPLAT_CHANNELS];
    assert_eq!(height.len(), terrain.height_len(), "height map is not height_res²");
    assert_eq!(biome.len(), terrain.splat_len() * BIOME_CHANNELS, "biome map is not splat_res² channels");
    assert_eq!(topology.len(), terrain.splat_len(), "topology map is not splat_res²");
    let _guard = one_at_a_time();
    // SAFETY: as `topology`, with the topology map checked against `splat_res` too.
    unsafe {
        (native.generate_splat)(
            map.as_mut_ptr(),
            terrain.splat_res,
            terrain.position,
            terrain.extent,
            world_seed + STAGE_SPLAT,
            loot_angle,
            biome_angle,
            height.as_ptr(),
            terrain.height_res,
            biome.as_ptr(),
            terrain.splat_res,
            topology.as_ptr(),
            terrain.splat_res,
        );
    }
    map
}
