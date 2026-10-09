//! `worldgen-lab mem` — where the memory goes, for any size, without running anything.
//!
//! The counterpart to `cost`: that says which stage to attack for a second, this says which array
//! to attack for a megabyte. Both tables are declared from `(seed, size)` alone, so a size this
//! machine cannot run is still answerable.

use worldgen::runtime::mem::{self, Footprint};
use worldgen::stages::erosion::Keep;
use worldgen::{terrain::maps, terrain};

use super::args::Args;

pub fn run(args: &Args) -> usize {
    let terrain = terrain::Terrain::new(args.size, args.position_y);

    println!("mem  size {}", args.size);
    println!(
        "  {} height cells, {} side cells",
        terrain.height_len(),
        terrain.splat_len()
    );

    for (label, keep) in [("search (Keep::HEIGHT_ONLY)", Keep::HEIGHT_ONLY), ("full (Keep::ALL)", Keep::ALL)] {
        let footprint = Footprint::default()
            .group("base layers", maps::footprint(&terrain))
            .group("erosion", worldgen::stages::erosion::footprint(&terrain, keep));
        println!("\n{label}");
        print!("{}", footprint.table());
    }

    println!(
        "\n  Peak is not the sum: the base layers stay live through erosion, so the totals above\n  \
         are the peak for a run that reaches erosion. Measure the real thing with\n  \
         scripts/perf/mem.ps1, which reads the OS commit high-water mark."
    );
    if !mem::tracking() {
        println!("  Built without --features memprofile, so nothing here is reconciled against a\n  \
                  tracking allocator; `cost --mem` with that feature on does the reconciliation.");
    }
    0
}
