//! `erosion --erosion diff`: one input through the CPU and the GPU loop, diffed per iteration and
//! per array — the GPU port's oracle, no capture needed.
//!
//! `--quirks` reaches the CPU side only (the GPU carries the shipped set), so a known-wrong quirk
//! such as `--quirks fma-water` is the control: it must report a divergence.

use std::time::Instant;

use worldgen::runtime::par::Par;
use worldgen::stages::erosion::{self, Backend, Keep, Output, Quirks, Trace, ARRAYS};
use worldgen::terrain::Terrain;

use super::args::Args;
use super::common::summarise;

pub fn run(args: &Args, height: &[i16], topology: &[i32], terrain: &Terrain, par: Par) -> usize {
    // Only what is compared survives a run, so the second does not start beside the first's maps.
    let erode = |backend: Backend, quirks: Quirks| -> (Kept, f64) {
        let started = Instant::now();
        let output = erosion::run(&erosion::Input {
            height,
            topology,
            terrain,
            ocean_level: 0.0,
            trig: args.trig,
            par,
            quirks,
            trace: Trace { hash: true, dump: &[] },
            profile: false,
            domains: false,
            activity: false,
            freeze: args.freeze,
            keep: Keep::HEIGHT_ONLY,
            backend,
        });
        (Kept::from(output), started.elapsed().as_secs_f64())
    };

    // GPU first: on a host short of commit, the driver's upload staging failed after a CPU run in
    // the same process even though the GPU alone succeeded.
    let (gpu, gpu_seconds) = erode(Backend::Gpu, Quirks::default());
    let Some(device) = gpu.device_seconds else {
        println!("  gpu   did not run (see the warning above) — nothing was compared");
        return summarise(1);
    };
    println!("  gpu   {gpu_seconds:.1}s  ({device:.2}s device, hashes downloaded every iteration)");
    let (cpu, cpu_seconds) = erode(Backend::Cpu, args.quirks);
    println!("  cpu   {cpu_seconds:.1}s  ({} threads, freeze {:?})", par.threads(), args.freeze);

    let mut failures = 0;
    println!("\n  array      first diverging iteration");
    for (k, name) in ARRAYS.iter().enumerate() {
        let first = cpu
            .iteration_hashes
            .iter()
            .zip(&gpu.iteration_hashes)
            .position(|(c, g)| c[k] != g[k]);
        match first {
            None if cpu.iteration_hashes.len() == gpu.iteration_hashes.len() => {
                println!("  {name:<10} EXACT  ({} iterations)", cpu.iteration_hashes.len())
            }
            None => {
                failures += 1;
                println!(
                    "  {name:<10} MISSING  (cpu {} rows, gpu {})",
                    cpu.iteration_hashes.len(),
                    gpu.iteration_hashes.len()
                );
            }
            Some(iteration) => {
                failures += 1;
                println!("  {name:<10} DIVERGES at iteration {iteration}");
            }
        }
    }

    let cells = cpu.height.iter().zip(&gpu.height).filter(|(c, g)| c != g).count();
    let metres = cpu
        .height_metres
        .iter()
        .zip(&gpu.height_metres)
        .filter(|(c, g)| c.to_bits() != g.to_bits())
        .count();
    failures += usize::from(cells + metres > 0);
    println!("\n  final height  i16 cells differing {cells}, f32 cells differing {metres}");
    summarise(failures)
}

struct Kept {
    iteration_hashes: Vec<[u64; 6]>,
    height: Vec<i16>,
    height_metres: Vec<f32>,
    device_seconds: Option<f64>,
}

impl From<Output> for Kept {
    fn from(o: Output) -> Kept {
        Kept {
            iteration_hashes: o.iteration_hashes,
            height: o.height,
            height_metres: o.height_metres,
            device_seconds: o.device_seconds,
        }
    }
}
