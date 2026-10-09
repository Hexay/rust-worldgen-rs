//! The product commands, `generate` and `chain`. Investigation and perf tooling is `worldgen-lab`
//! (`src/lab/`). Each command returns its failure count, which becomes the exit code.

// Shared with worldgen-lab, which reads a different subset of the flags.
#[allow(dead_code)]
pub mod args;
pub mod chain;
pub mod entry;
pub mod env;
pub mod generate;

pub fn run() -> ! {
    entry::run(&args::main_usage(),|command, args| {
        Some(match command {
            "chain" => chain::run(args),
            "generate" => generate::run(args),
            _ => return None,
        })
    })
}
