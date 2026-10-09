//! `worldgen-lab trace --trace DIR` — what this capture can answer, before spending an hour on it.
//!
//! Exists because the choice of trace is a silent input to every other command. See
//! [`worldgen::oracle::traceaudit`].

use super::args::Args;
use super::common::fail;

pub fn run(args: &Args) -> usize {
    let Some(trace) = args.trace.clone() else { fail("trace needs --trace DIR") };
    if !trace.is_dir() {
        fail(&format!("{} is not a directory", trace.display()));
    }

    let capabilities = worldgen::oracle::traceaudit::capabilities(&trace);
    println!("trace {}", trace.display());
    for capability in &capabilities {
        println!(
            "  {:<24} {}",
            capability.name,
            if capability.present { "yes" } else { "NO" }
        );
    }
    let missing = capabilities.iter().filter(|c| !c.present).count();
    println!();
    for capability in capabilities.iter().filter(|c| !c.present) {
        println!("  no {:<22} blocks {}", capability.name, capability.blocks);
    }
    // A non-zero exit so a sweep script can gate on it rather than parsing this text.
    missing
}
