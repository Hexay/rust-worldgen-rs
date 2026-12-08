//! The product commands, `generate`, `doctor` and `chain`. Investigation and perf tooling is
//! `worldgen-lab` (`src/lab/`). Each command returns its failure count, which becomes the exit code.

// Shared with worldgen-lab, which reads a different subset of the flags.
#[allow(dead_code)]
pub mod args;
pub mod artefacts;
pub mod chain;
pub mod doctor;
pub mod entry;
pub mod env;
pub mod generate;
pub mod rustmapgen_job;
pub mod search;

pub fn run() -> ! {
    entry::run(&args::main_usage(),|command, args| {
        Some(match command {
            "chain" => chain::run(args),
            "doctor" => doctor::run(args),
            "generate" => generate::run(args),
            "rustmapgen-job" => rustmapgen_job::run(args),
            "search" => search::run(args),
            "search-worker" => search::worker::run(args),
            _ => return None,
        })
    })
}
