//! `worldgen-lab reuse --size N --seeds A,B[,..]` — does `RustNative` carry one seed's state into
//! the next call in the same process?
//!
//! Prints an FNV-1a hash per base layer per seed, in two orders:
//!
//! - `seq`: the four generators for each seed in turn, as a worker reusing its process would.
//! - `interleaved`: every seed's `generate_height` first, then each seed's other three on its own
//!   height map — the order two concurrent candidates in one process could produce. If
//!   `generate_height` leaves seed-dependent state, the earlier seeds' rows differ here.
//! - `resumed`: the first seed's other three once more, with no height call — a memo hit.
//!
//! The control is a fresh process per seed (`--seeds B` alone); every row must match it.

use worldgen::stages::base_layers::layers;
use worldgen::{math::seed, runtime::config::WorldConfig, terrain};

use super::args::Args;
use super::common::{fail, load_native};

pub fn run(args: &Args) -> usize {
    let Some(seeds) = &args.search.seeds else { fail("reuse needs --seeds A,B") };
    let seeds: Vec<u32> = seeds.iter().collect();
    let terrain = terrain::Terrain::new(args.size, args.position_y);
    let native = load_native(args);
    let config = WorldConfig::default();
    println!("reuse  size {}  seeds {seeds:?}", args.size);

    for &world in &seeds {
        let (loot, biome) = seed::axis_angles(world);
        let maps = layers::run(&native, &terrain, world, loot, biome, &config);
        print_row("seq", world, &[&maps.bytes("height"), &maps.bytes("biome"),
            &maps.bytes("topology"), &maps.bytes("splat")]);
    }

    let heights: Vec<Vec<i16>> = seeds
        .iter()
        .map(|&world| {
            let (loot, biome) = seed::axis_angles(world);
            layers::height(&native, &terrain, world, loot, biome, &config)
        })
        .collect();
    for (&world, height) in seeds.iter().zip(&heights) {
        rest("interleaved", &native, &terrain, &config, world, height);
    }
    // A memoised height: the first seed's other three again, after every seed ran in full, with
    // no `generate_height` call of its own — what a height cache hit on a repeated seed does.
    rest("resumed", &native, &terrain, &config, seeds[0], &heights[0]);
    0
}

/// Biome, topology and splat for `world` on its own height map, then the row.
fn rest(mode: &str, native: &worldgen::terrain::native::RustNative, terrain: &terrain::Terrain,
    config: &WorldConfig, world: u32, height: &[i16]) {
    let (loot, angle) = seed::axis_angles(world);
    let biome = layers::biome(native, terrain, world, loot, angle, config, height);
    let topology = layers::topology(native, terrain, world, loot, angle, config, height, &biome);
    let splat = layers::splat(native, terrain, world, loot, angle, height, &biome, &topology);
    let height: Vec<u8> = height.iter().flat_map(|v| v.to_le_bytes()).collect();
    let topology: Vec<u8> = topology.iter().flat_map(|v| v.to_le_bytes()).collect();
    print_row(mode, world, &[&height, &biome, &topology, &splat]);
}

fn print_row(mode: &str, world: u32, layers: &[&[u8]; 4]) {
    let [h, b, t, s] = (*layers).map(fnv);
    println!("  {mode:<11} seed {world:>10}  height {h:016x} biome {b:016x} topology {t:016x} splat {s:016x}");
}

fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325, |hash, &b| (hash ^ u64::from(b)).wrapping_mul(0x100000001b3))
}
