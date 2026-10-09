use worldgen::formats::snapshots::snapshot_dir;
use worldgen::stagekit::path::dump;
use worldgen::stages;

use super::args::Args;
use super::common::{fail, load_context, load_native, summarise};

/// `GenerateRiverLayout` — the first layout stage, and the only one that needs no monuments.
pub fn run(args: &Args) -> usize {
    println!("rivers  size {}", args.size);
    let context = load_context(args, "GenerateRiverLayout");
    let native = load_native(args);
    // SAFETY: as `worldgen`'s `terrain_carve::simplex_unsigned`, which is `pub(crate)` in a
    // `pub(crate)` module and so not callable from this binary.
    let noise = |x: f32| unsafe { (native.simplex1d)(x) } * 0.5 + 1.0;
    let sampler = context.sampler(args.slerp, args.wide_normals);

    let started = std::time::Instant::now();
    let generated = stages::river::layout::generate(&sampler, &noise);
    println!(
        "  {} rivers in {:.1}s  (slerp {})",
        generated.rivers.len(),
        started.elapsed().as_secs_f64(),
        args.slerp.name()
    );

    let tally: Vec<String> = stages::river::layout::TALLY
        .iter()
        .map(|c| c.load(std::sync::atomic::Ordering::Relaxed).to_string())
        .collect();
    println!(
        "  tally low/norm/walk/self/rise/block/river/short/oceansteps/leftocean {}",
        tally.join(" ")
    );

    if args.report > 0 {
        println!("  {} candidates in scan order:", generated.candidates.len());
        for (start, nodes) in &generated.candidates {
            println!("    ({:>8.1},{:>8.1},{:>8.1})  {nodes} nodes", start.x, start.y, start.z);
        }
    }

    let truth = match &args.truth {
        Some(truth) => truth,
        None => return 0,
    };
    let truth_dir = match truth.join("paths.json").exists() {
        true => truth.clone(),
        false => snapshot_dir(truth, "GenerateRiverLayout")
            .unwrap_or_else(|| fail("no GenerateRiverLayout snapshot found")),
    };

    println!("\ndiff against {}", truth_dir.display());
    let expected = dump::read(&truth_dir, "River")
        .unwrap_or_else(|message| fail(&format!("cannot read path dump: {message}")));

    // Walking from each game river's own start isolates walk fidelity from candidate ordering and
    // pruning: points[0] survives Smoothen and Resample, so a truth river's start is a valid seed.
    for entry in &expected {
        let start = entry.points[0];
        let height = sampler.get_height(start);
        print!(
            "  {} start ({}, {})  height {}",
            entry.name,
            start.x,
            start.z,
            if height == start.y { "EXACT".to_string() } else { format!("{height} vs {}", start.y) }
        );
        let before = stages::river::layout::tally_snapshot();
        match stages::river::layout::walk_from(&sampler, &noise, start) {
            Some(river) => {
                let mine = [river];
                println!();
                dump::diff("  walk", &mine, std::slice::from_ref(entry));
            }
            None => println!("  walk ENDED {}", stages::river::layout::tally_delta(&before)),
        }
    }

    summarise(dump::diff("rivers", &generated.rivers, &expected))
}
