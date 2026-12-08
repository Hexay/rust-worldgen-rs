use worldgen::{formats::le, terrain::maps, runtime::par, stages, terrain, oracle::verify};

use super::args::Args;
use super::common::{
    fail, print_activity, print_domains, print_frozen, print_profile, print_quiet_bands,
    print_transport_hops,
    read_snapshot,
    resolve_input_dir, summarise,
};

pub fn run(args: &Args) -> usize {
    let truth = args
        .truth
        .clone()
        .or_else(|| args.input.clone())
        .unwrap_or_else(|| fail("erosion needs --input (and usually --truth)"));

    println!("erosion  size {}", args.size);
    // Erosion reads only height and topology, so it resolves the directory without loading a
    // Context — a trace missing biome.bin can still be checked here.
    let input_dir = resolve_input_dir(args, "GenerateErosion");

    let terrain = terrain::Terrain::new(args.size, args.position_y);
    let read = |name: &str| input_dir.join(name);
    let height = maps::read_i16(&read("height.bin"))
        .unwrap_or_else(|e| fail(&format!("cannot read {}: {e}", read("height.bin").display())));
    let topology = maps::read_i32(&read("topology.bin"))
        .unwrap_or_else(|e| fail(&format!("cannot read {}: {e}", read("topology.bin").display())));

    let par = par::Par::new(args.threads);
    if args.erosion_diff {
        return super::erosion_diff::run(args, &height, &topology, &terrain, par);
    }
    let started = std::time::Instant::now();
    let eroded = stages::erosion::run(&stages::erosion::Input {
        height: &height,
        topology: &topology,
        terrain: &terrain,
        ocean_level: 0.0,
        trig: args.trig,
        par,
        quirks: args.quirks,
        trace: stages::erosion::Trace {
            hash: args.iter_truth.is_some() || args.iter_hashes.is_some(),
            dump: &args.dump_iters,
        },
        profile: args.profile,
        domains: args.domains,
        activity: args.activity,
        freeze: args.freeze,
        // This command diffs the height map and nothing else, so it asks for nothing else. That is
        // also what makes it a check of the FUSED path rather than the materialised one: with
        // `Keep::ALL` the angle map still exists and the one-row scratch is only half exercised.
        keep: worldgen::stages::erosion::Keep::HEIGHT_ONLY,
        backend: args.erosion,
    });
    println!(
        "  512 iterations in {:.1}s  ({} threads, trig {:?})",
        started.elapsed().as_secs_f64(),
        par.threads(),
        args.trig
    );
    if let Some(seconds) = eroded.device_seconds {
        println!("  on the GPU: {seconds:.3}s of device time");
    }
    print_profile(&eroded.profile, args);
    print_domains(&eroded.domains);
    print_transport_hops(&eroded.transport_hops);
    print_activity(
        &eroded.activity,
        terrain.height_res as usize,
        (terrain.height_res as usize).div_ceil(stages::erosion::BAND_ROWS),
    );
    print_frozen(eroded.frozen);
    print_quiet_bands(
        &eroded.band_hops,
        (terrain.height_res as usize).div_ceil(stages::erosion::BAND_ROWS),
    );

    // Pre-quantisation, so an A/B that agrees on the i16 map can still be scored on the f32 field
    // the splat stage's delta is taken from. The trace has no f32 height to diff against; this is
    // for comparing two runs of the port.
    println!(
        "  height f32 fnv  {:016x}",
        stages::erosion::hash_floats(&eroded.height_metres)
    );

    let bytes = maps::to_bytes_i16(&eroded.height);
    if let Some(out) = &args.out {
        std::fs::create_dir_all(out)
            .and_then(|()| std::fs::write(out.join("height.bin"), &bytes))
            .unwrap_or_else(|e| fail(&format!("cannot write height.bin under {}: {e}", out.display())));
    }

    if let Some(path) = &args.iter_hashes {
        let text: String = eroded
            .iteration_hashes
            .iter()
            .enumerate()
            .map(|(i, row)| {
                let columns: Vec<String> = row.iter().map(|hash| format!("{hash:016x}")).collect();
                format!("{i} {}\n", columns.join(" "))
            })
            .collect();
        std::fs::write(path, text).unwrap_or_else(|e| fail(&format!("cannot write {}: {e}", path.display())));
    }

    println!("\ndiff against {}", truth.display());

    let mut failures = 0;
    if let Some(path) = &args.iter_truth {
        if !verify::iterations(&eroded.iteration_hashes, &stages::erosion::ARRAYS, path) {
            failures += 1;
        }
    }
    for (iteration, arrays) in &eroded.iteration_dumps {
        let dir = args.iter_dump_dir.clone().unwrap_or_else(|| truth.join("erosion"));
        for (name, ours) in ["height", "water", "angle", "flux"].iter().zip(arrays) {
            verify::iteration_dump(
                *iteration,
                name,
                ours,
                &dir.join(format!("{name}-{iteration:03}.bin")),
                terrain.height_res as usize,
                args.report.max(6),
            );
        }
    }

    let expected = match read_snapshot(&truth, "GenerateErosion", "height") {
        Some(expected) => expected,
        None => {
            println!("  height    no GenerateErosion snapshot found");
            return failures + 1;
        }
    };

    let matched = verify::layer("height", &bytes, &expected, 2);
    if !matched && args.report > 0 {
        let expected: Vec<i16> = le::values(&expected, i16::from_le_bytes).collect();
        verify::explain(
            &eroded.height,
            &expected,
            &eroded.height_metres,
            &eroded.min_height,
            terrain.height_res as usize,
            args.report,
        );
    }
    summarise(failures + usize::from(!matched))
}
