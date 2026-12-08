//! The process entry both binaries share: freshness banner, argument parsing, process-wide debug
//! sinks, dispatch, exit code.
//! Compiled into `worldgen` and `worldgen-lab` alike (the latter via `#[path]`).

use super::args::{self, Args};
use super::env::FromEnv;

/// The exit code for a run that could not start or finish, kept outside the failure counts.
pub const COULD_NOT_RUN: i32 = 255;

pub fn fail(message: &str) -> ! {
    eprintln!("{message}");
    std::process::exit(COULD_NOT_RUN);
}

/// `dispatch` returns the command's failure count, or `None` for a command this binary lacks.
pub fn run(usage: &str, dispatch: impl Fn(&str, &Args) -> Option<usize>) -> ! {
    // Printed before AND after: one line at the top scrolls away on a long run. Before `parse`
    // because a stale binary rejects arguments the current sources accept, and `fail` exits.
    let stale = worldgen::oracle::freshness::stale();
    if let Some(stale) = &stale {
        eprintln!("!! {stale}\n");
    }

    let mut raw = std::env::args().skip(1);
    let command = raw.next().unwrap_or_default();
    let args = match args::parse(&command, raw) {
        Ok(args) => args,
        Err(message) => fail(&format!("{message}\n\n{usage}")),
    };
    worldgen::pipeline::install_process_sinks(&<worldgen::runtime::inputs::Debug as FromEnv>::from_env(&args));

    let failures = dispatch(&command, &args)
        .unwrap_or_else(|| fail(&format!("unknown command {command:?}\n\n{usage}")));

    if let Some(stale) = &stale {
        eprintln!("\n!! {stale}");
    }
    // Clamped: a POSIX shell keeps the low byte, so 256 failures (or a 26M-draw overrun) read as 0.
    std::process::exit(failures.min(COULD_NOT_RUN as usize - 1) as i32);
}
