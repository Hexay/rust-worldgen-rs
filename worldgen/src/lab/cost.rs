//! Per-stage wall time, and the cumulative cost of disqualifying a candidate seed at each exit.
//!
//! Runs the ported stages end to end from `(seed, size)` alone, so it needs no trace — which is the
//! point: the budget has to be measurable at any size, including ones no trace exists for.
//!
//! Erosion and the layout stages are fed the base layers rather than the real pre-stage maps. The
//! arrays are the right shape and size, which is what the timing depends on, but the terrain is not
//! what the game would have had at that point, so these numbers are costs and not a correctness
//! check. `task verify` is the correctness check.

use std::time::Instant;

use worldgen::terrain::context::Context;
use worldgen::{runtime::config, runtime::par, math::seed, stages, terrain};

use super::args::Args;
use super::common::{format_seconds, load_native, print_domains, print_profile};

struct Row {
    stage: &'static str,
    seconds: f64,
    /// What a filter could reject on once this stage has run.
    decides: &'static str,
}

pub fn run(args: &Args) -> usize {
    let terrain = terrain::Terrain::new(args.size, args.position_y);
    let native = load_native(args);
    let threads = par::Par::new(args.threads);

    println!("cost  seed {} size {}", args.seed, args.size);
    println!(
        "  {} height cells, {} side cells, {} erosion threads",
        terrain.height_len(),
        terrain.splat_len(),
        threads.threads()
    );

    let mut rows = Vec::new();

    let started = Instant::now();
    let (loot_angle, biome_angle) = seed::axis_angles(args.seed);
    rows.push(Row {
        stage: "axis angles",
        seconds: started.elapsed().as_secs_f64(),
        decides: "biome orientation",
    });

    let started = Instant::now();
    let maps = stages::base_layers::layers::run(
        &native,
        &terrain,
        args.seed,
        loot_angle,
        biome_angle,
        &config::WorldConfig::default(),
    );
    rows.push(Row {
        stage: "base layers",
        seconds: started.elapsed().as_secs_f64(),
        decides: "height, biome, topology, splat",
    });

    let started = Instant::now();
    let eroded = stages::erosion::run(&stages::erosion::Input {
        height: &maps.height,
        topology: &maps.topology,
        terrain: &terrain,
        ocean_level: 0.0,
        trig: args.trig,
        par: threads,
        quirks: args.quirks,
        trace: stages::erosion::Trace::default(),
        profile: args.profile,
        domains: args.domains,
        activity: args.activity,
        // Nothing downstream of erosion here reads delta, and it plus its pre-erosion copy are
        // 134 MB at size 4500 — the cost path is the seed-search path, so it declines them.
        freeze: args.freeze,
        keep: stages::erosion::Keep::HEIGHT_ONLY,
        backend: args.erosion,
    });
    rows.push(Row {
        stage: "GenerateErosion",
        seconds: started.elapsed().as_secs_f64(),
        decides: "eroded terrain",
    });
    // The seed-only A/B oracle for `--freeze`: equal f32 fields mean equal `height` and `delta`.
    println!("  height f32 fnv  {:016x}", stages::erosion::hash_floats(&eroded.height_metres));

    let erosion_profile = eroded.profile;
    let erosion_domains = eroded.domains;
    let context = Context {
        terrain,
        height: eroded.height,
        topology: maps.topology,
        biome: maps.biome.into(),
        splat: maps.splat,
        placement: None,
        // cost runs from (seed, size) with no trace, so there is no captured water or alpha to
        // load — and nothing downstream of erosion here samples either.
        water: None,
        alpha: None,
    };
    let sampler = context.sampler(args.slerp, args.wide_normals);
    // SAFETY: as `worldgen`'s `terrain_carve::simplex_unsigned`, which is `pub(crate)` in a
    // `pub(crate)` module and so not callable from this binary.
    let noise = |x: f32| unsafe { (native.simplex1d)(x) } * 0.5 + 1.0;

    let started = Instant::now();
    let rivers = stages::river::layout::generate(&sampler, &noise);
    rows.push(Row {
        stage: "GenerateRiverLayout",
        seconds: started.elapsed().as_secs_f64(),
        decides: "river layout",
    });
    println!("  ({} rivers)", rivers.rivers.len());

    println!("\n  {:<22} {:>10} {:>12}   rejects on", "stage", "time", "cumulative");
    let mut cumulative = 0.0;
    for row in &rows {
        cumulative += row.seconds;
        println!(
            "  {:<22} {:>10} {:>12}   {}",
            row.stage,
            format_seconds(row.seconds),
            format_seconds(cumulative),
            row.decides
        );
    }

    println!("\n  cumulative is the cost to disqualify one seed at that exit.");
    print_profile(&erosion_profile, args);
    print_domains(&erosion_domains);
    print_memory(&context.terrain, args);
    0
}

/// The declared per-array footprint for this run, reconciled against what was actually allocated.
///
/// Printed from `cost` rather than only from `mem` because the reconciliation needs a real run:
/// a table nobody measured is a table that can be wrong in exactly the way that matters.
fn print_memory(terrain: &terrain::Terrain, args: &Args) {
    if !args.mem {
        return;
    }
    let footprint = worldgen::runtime::mem::Footprint::default()
        .group("base layers", worldgen::terrain::maps::footprint(terrain))
        .group(
            "erosion",
            stages::erosion::footprint(terrain, stages::erosion::Keep::HEIGHT_ONLY),
        );
    print!("{}", footprint.table());
    print!("{}", worldgen::runtime::mem::reconcile(footprint.total()));
}
