use worldgen::{runtime::config, terrain::maps, math::seed, stages, terrain, oracle::verify};

use super::args::Args;
use super::common::{load_native, read_snapshot, summarise};

pub fn run(args: &Args) -> usize {
    let terrain = terrain::Terrain::new(args.size, args.position_y);
    let (loot_angle, biome_angle) = seed::axis_angles(args.seed);

    println!("layers  seed {} size {}", args.seed, args.size);
    println!("  height res {}  side res {}", terrain.height_res, terrain.splat_res);
    println!("  lootAxisAngle {loot_angle}  biomeAxisAngle {biome_angle}");

    let native = load_native(args);

    let started = std::time::Instant::now();
    let generated = stages::base_layers::layers::run(
        &native,
        &terrain,
        args.seed,
        loot_angle,
        biome_angle,
        &config::WorldConfig::default(),
    );
    println!("  generated in {:.2}s", started.elapsed().as_secs_f64());

    if let Some(out) = &args.out {
        generated
            .write(out)
            .unwrap_or_else(|e| super::common::fail(&format!("cannot write layers under {}: {e}", out.display())));
    }

    let truth = match &args.truth {
        Some(truth) => truth,
        None => return 0,
    };

    println!("\ndiff against {}", truth.display());
    let mut failures = 0;
    for layer in maps::LAYERS {
        let stage = match layer {
            "height" => "GenerateHeight",
            "biome" => "GenerateBiome",
            "topology" => "GenerateTopology",
            _ => "GenerateSplat",
        };
        let element = if layer == "height" { 2 } else { 1 };
        match read_snapshot(truth, stage, layer) {
            Some(expected) => {
                if !verify::layer(layer, &generated.bytes(layer), &expected, element) {
                    failures += 1;
                }
            }
            None => {
                println!("  {layer:9} no snapshot found");
                failures += 1;
            }
        }
    }
    summarise(failures)
}
