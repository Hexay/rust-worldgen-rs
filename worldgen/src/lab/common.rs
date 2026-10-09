//! Setup every command repeats: resolving `--input`/`--truth` to a snapshot directory, loading the
//! native library, and reporting the tally.

use std::path::{Path, PathBuf};

use worldgen::terrain::context::Context;
use worldgen::runtime::domain::{self, Domain};
use worldgen::terrain::native::RustNative;
use worldgen::runtime::par;
use worldgen::runtime::profile::Profile;
use worldgen::stages::erosion::{Activity, Frozen};
use worldgen::formats::snapshots::{snapshot_before, snapshot_dir};

use super::args::Args;

pub use super::entry::fail;

/// `--input` is either a single snapshot directory or a trace's `snapshots/`, in which case the
/// stage's own `-in` snapshot wins over the previous stage's output.
pub fn resolve_input_dir(args: &Args, stage: &str) -> PathBuf {
    let dir = match &args.input {
        Some(dir) if dir.join("height.bin").exists() => dir.clone(),
        Some(dir) => snapshot_dir(dir, &format!("{stage}-in"))
            .or_else(|| snapshot_before(dir, stage))
            .unwrap_or_else(|| fail(&format!("no snapshot found before {stage}"))),
        None => fail("this command needs --input"),
    };
    println!("  input  {}", dir.display());
    dir
}

/// The terrain and the three sampled maps, from the snapshot taken before `stage` ran.
pub fn load_context(args: &Args, stage: &str) -> Context {
    let dir = resolve_input_dir(args, stage);
    Context::load(args.size, args.position_y, &dir).unwrap_or_else(|message| fail(&message))
}

pub fn load_native(args: &Args) -> RustNative {
    RustNative::load(&super::env::dll(args))
        .unwrap_or_else(|message| fail(&format!("cannot load RustNative: {message}")))
}

pub fn read_snapshot(root: &Path, stage: &str, layer: &str) -> Option<Vec<u8>> {
    let dir = snapshot_dir(root, stage)?;
    std::fs::read(dir.join(format!("{layer}.bin"))).ok()
}

pub use worldgen::runtime::profile::format_seconds;

/// The inside-a-stage split, sorted by cost — the counterpart to `cost`'s per-stage table.
/// Honours `--profile-baseline` (adds a speedup column) and `--profile-save`.
pub fn print_profile(profile: &Profile, args: &Args) {
    if !profile.enabled() {
        return;
    }
    // Measured AFTER the stage, never before: the probe would otherwise leave 192 MB of its own
    // dirty pages and a scoured cache for the very passes being timed.
    let mut profile = profile.clone();
    if args.bandwidth {
        profile.measure_ceiling(par::Par::new(args.threads));
    }
    let profile = &profile;
    let baseline = args.profile_baseline.as_ref().and_then(|path| match Profile::load(path) {
        Ok(loaded) => Some(loaded),
        Err(error) => {
            eprintln!("  cannot read baseline {}: {error}", path.display());
            None
        }
    });
    print!("{}", profile.table(baseline.as_ref()));

    if let Some(path) = &args.profile_save {
        match profile.save(path) {
            Ok(()) => println!("  saved profile to {}", path.display()),
            Err(error) => eprintln!("  cannot write {}: {error}", path.display()),
        }
    }
}

/// The observed range of each instrumented cast, and whether the two cast semantics agreed on it.
pub fn print_domains(domains: &[Domain]) {
    if !domains.is_empty() {
        print!("{}", domain::table(domains));
    }
}

/// How far `transport` reaches, as a share of all cells of all iterations.
///
/// Printed beside the domains because the extremes alone cannot say whether a long hop is one
/// pathological cell or the common case, and that is the difference between a haloable pass and an
/// unhaloable one. See docs/perf/PERF-EROSION.md §13.
pub fn print_transport_hops(hops: &[u64]) {
    if hops.is_empty() {
        return;
    }
    let total: u64 = hops.iter().sum();
    println!("\n  transport row hop |dz|      cells         share");
    for (bucket, &count) in hops.iter().enumerate() {
        let label = match bucket {
            0 => "< 1".to_string(),
            b if b == hops.len() - 1 => format!(">= {}", 1u32 << (b - 1)),
            b => format!("{} .. {}", 1u32 << (b - 1), 1u32 << b),
        };
        println!("  {label:>16} {count:>16} {:>12.6}%", 100.0 * count as f64 / total as f64);
    }
}

/// How much of the map the sweep left alone, and therefore what a region skip could ever be worth.
///
/// The inert-**band** column is the one that prices anything: a worker chunks at `BAND_ROWS`, so a
/// skip finer than a band saves no traffic. Cells and rows are printed beside it because a large
/// cell share with a near-zero band share is the signature of inertness that is *scattered*, which
/// no blocking scheme can collect — and that is a different answer from "the map is busy".
pub fn print_activity(activity: &[Activity], res: usize, bands: usize) {
    if activity.is_empty() {
        return;
    }
    let cells = (res * res) as f64;
    let share = |get: fn(&Activity) -> u64, total: f64| {
        let mut all: Vec<f64> =
            activity.iter().map(|a| 100.0 * get(a) as f64 / total).collect();
        all.sort_by(|a, b| a.partial_cmp(b).unwrap());
        (all[0], all[all.len() / 2], all[all.len() - 1])
    };
    let lines = (res.div_ceil(16) * res) as f64;
    let (cell_lo, cell_mid, cell_hi) = share(|a| a.inert_cells, cells);
    let (line_lo, line_mid, line_hi) = share(|a| a.inert_lines, lines);
    let (row_lo, row_mid, row_hi) = share(|a| a.inert_rows, res as f64);
    let (band_lo, band_mid, band_hi) = share(|a| a.inert_bands, bands as f64);

    println!("\n  bit-identical after the sweep, over {} iterations", activity.len());
    println!("  {:>22} {:>9} {:>9} {:>9}", "", "min", "median", "max");
    println!("  {:>22} {cell_lo:>8.2}% {cell_mid:>8.2}% {cell_hi:>8.2}%", "cells");
    println!("  {:>22} {line_lo:>8.2}% {line_mid:>8.2}% {line_hi:>8.2}%", "whole 64B lines");
    println!("  {:>22} {row_lo:>8.2}% {row_mid:>8.2}% {row_hi:>8.2}%", "whole rows");
    println!("  {:>22} {band_lo:>8.2}% {band_mid:>8.2}% {band_hi:>8.2}%", "whole worker bands");
}

/// What `--freeze` took out of the walk, and what that is worth in traffic — docs/perf/PERF-EROSION.md §18.
///
/// The line share is the one that prices it: the sweep and transport read whole cache lines, so a
/// frozen cell in a line the sweep still enters costs exactly what a live one does. The saving is
/// against the 791 GB the two passes cannot otherwise avoid moving (§14).
pub fn print_frozen(frozen: Option<Frozen>) {
    let Some(f) = frozen else {
        return;
    };
    let pct = |part: u64, whole: u64| 100.0 * part as f64 / whole as f64;
    println!("\n  deep-ocean freeze at {:.1} m", f.depth);
    println!("    cells frozen      {:>12}  {:>6.2}%", f.cells, pct(f.cells, f.total_cells));
    println!(
        "    cells deep enough {:>12}  {:>6.2}%   (one interval per row captures {:.0}% of them)",
        f.deep_cells,
        pct(f.deep_cells, f.total_cells),
        pct(f.cells, f.deep_cells.max(1))
    );
    println!("    whole 64B lines   {:>12}  {:>6.2}%", f.lines, pct(f.lines, f.total_lines));
    println!("    rows entirely     {:>12}", f.rows);
    println!(
        "    band imbalance    {:>12.2}x  busiest worker over the mean, AFTER weighting the split",
        f.band_imbalance
    );
    // A share, not a byte count: the compulsory floor is a per-size number and quoting 4500's here
    // would read as a measurement at every other size.
    println!(
        "    sweep+transport traffic removed  ~{:.1}%",
        pct(f.lines, f.total_lines)
    );
}

/// Whether any band stays quiet long enough to be temporally blocked — docs/perf/PERF-EROSION.md §16.
///
/// A block of `T` iterations over a `B`-row band needs a halo of `T * (max|dz| + 2)` rows each side,
/// and the tile has to fit a 60 MB share of L3 at ~305 rows. With `B = 200` that leaves 52 halo rows
/// and `T = 8`, so a band passes only while its worst hop stays under 4.5 for the whole block.
pub fn print_quiet_bands(hops: &[f32], bands: usize) {
    const T: usize = 8;
    const BUDGET: f32 = 4.5;
    if hops.is_empty() || bands == 0 {
        return;
    }

    // Worst hop each band reaches over each run of T consecutive iterations — the value a block
    // starting there would have to halo for.
    let mut blocks: Vec<f32> = Vec::new();
    for start in (0..hops.len() / bands).step_by(T) {
        for band in 0..bands {
            let worst = (start..(start + T).min(hops.len() / bands))
                .map(|iteration| hops[iteration * bands + band])
                .fold(0f32, f32::max);
            blocks.push(worst);
        }
    }

    let passing = blocks.iter().filter(|&&worst| worst < BUDGET).count();
    blocks.sort_by(f32::total_cmp);
    let at = |q: f64| blocks[((blocks.len() - 1) as f64 * q) as usize];

    println!("\n  quiet-band screen  ({bands} bands x {T} iterations, halo budget |dz| < {BUDGET})");
    println!("    band-blocks              {:>12}", blocks.len());
    println!(
        "    under budget             {:>12}   {:.2}%",
        passing,
        100.0 * passing as f64 / blocks.len() as f64
    );
    println!("    block worst |dz|   p50 {:>8.2}   p90 {:>8.2}", at(0.5), at(0.9));
    println!(
        "                       p99 {:>8.2}   max {:>8.2}",
        at(0.99),
        blocks[blocks.len() - 1]
    );
}

pub fn summarise(failures: usize) -> usize {
    if failures == 0 {
        println!("\nbit-exact");
    }
    failures
}
