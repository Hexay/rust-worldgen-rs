//! Whether this binary was built from the sources currently on disk.
//!
//! **The single most expensive mistake this harness allows.** `cargo test --release` does not
//! refresh `worldgen.exe`, so editing a stage and running `chain` or `stage` re-runs the PREVIOUS
//! build against the new trace. Wrong numbers that look right cost more than a crash.
//!
//! A warning rather than a refusal: the tree can change under a running binary, so "a source file
//! is newer than the binary" is a routine state that must not block a run. The banner is printed
//! twice, before and after, because the interesting output is in between and a single line at the
//! top scrolls away.

use std::path::Path;
use std::time::SystemTime;

/// Source files newer than the running binary, if the sources can be found at all.
///
/// `None` means "nothing to report": either everything is older than the binary, or this is a
/// deployed copy with no source tree beside it, which is not a fault.
pub fn stale() -> Option<Stale> {
    let exe = std::env::current_exe().ok()?;
    let built = modified(&exe)?;
    let src = Path::new(env!("MAPX_SRC_DIR"));
    if !src.is_dir() {
        return None;
    }

    let mut newest: Option<(std::path::PathBuf, SystemTime)> = None;
    let mut count = 0usize;
    for file in rust_files(src) {
        let Some(at) = modified(&file) else { continue };
        if at <= built {
            continue;
        }
        count += 1;
        if newest.as_ref().is_none_or(|(_, best)| at > *best) {
            newest = Some((file, at));
        }
    }
    let (file, _) = newest?;
    Some(Stale { count, newest: file.strip_prefix(src).unwrap_or(&file).to_path_buf() })
}

pub struct Stale {
    /// How many source files are newer, so a single stray touched file reads differently from a
    /// whole edited subsystem.
    pub(crate) count: usize,
    pub(crate) newest: std::path::PathBuf,
}

impl std::fmt::Display for Stale {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "STALE BINARY — {} source file(s) are newer than this executable, newest {}. \
             These numbers describe the PREVIOUS build. Run `cargo build --release` first; \
             `cargo test` does not refresh the binary.",
            self.count,
            self.newest.display()
        )
    }
}

/// Every `.rs` under `root`, recursively. Deliberately not a crate dependency — this runs before
/// every command and must not be a reason the binary fails to start.
fn rust_files(root: &Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
    }
    out
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).ok()?.modified().ok()
}

#[cfg(test)]
mod tests;
