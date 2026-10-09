//! What a trace can answer, checked before anything is scored against it.
//!
//! **A clean run against a trace that cannot answer the question is the worst result this harness
//! produces**, because it is indistinguishable from a clean run that could: a stage that errors on
//! a missing input is patched from the capture, and every stage after it then scores against the
//! game's own state rather than the port's.
//!
//! So the capabilities are reported up front, as a header, and the reader is told what the run
//! could not reach.

use std::path::Path;

/// One thing a trace either carries or does not, and what is unscoreable without it.
pub struct Capability {
    pub name: &'static str,
    pub present: bool,
    /// What cannot be scored when this is missing. Empty when present.
    pub blocks: &'static str,
}

/// Every capability `chain` and `stage` depend on, in the order a run needs them.
///
/// Deliberately a fixed list rather than a scan: the point is to name what is ABSENT, and a scan
/// of what exists can only ever report what is there.
pub fn capabilities(trace: &Path) -> Vec<Capability> {
    vec![
        Capability {
            name: "stages.jsonl",
            present: trace.join("stages.jsonl").is_file(),
            blocks: "everything — it is the only source of the real per-stage order",
        },
        Capability {
            name: "snapshots",
            present: trace.join("snapshots").is_dir(),
            blocks: "every per-stage boundary",
        },
        Capability {
            name: "monuments.json",
            present: trace.join("monuments.json").is_file(),
            blocks: "the decor and monument placers — spawnedCount is per-run and cannot be borrowed",
        },
        Capability {
            name: "dungeon.json",
            present: resolvable(trace, "dungeon.json"),
            blocks: "both dungeon stages, which write no map and are scoreable only from the dump",
        },
        Capability {
            name: "env_volumes.json",
            present: resolvable(trace, "env_volumes.json"),
            blocks: "the three stages gating on EnvironmentManager against live scene colliders",
        },
        Capability {
            name: "world.json",
            present: trace.join("world.json").is_file(),
            blocks: "the stages reading the final world dump — absent on a truncated capture",
        },
        Capability {
            name: "paths.json",
            present: trace.join("paths.json").is_file(),
            blocks: "the object placers that read the finished path set",
        },
        Capability {
            name: "procgenNodes",
            present: has_procgen_nodes(trace),
            blocks: "the four layout stages — without it they error and are patched, and a patched \
                     stage hands every later stage the game's own state, so the walk reads clean",
        },
        Capability {
            name: "landmark pathConnects",
            present: has_dumped_connects(trace),
            blocks: "nothing outright: the connect world positions are reconstructed instead, which \
                     is 1-2 ulps out on any monument with a scaled ancestor",
        },
    ]
}

/// Run state this trace can get hold of, its own or another capture of the same world's.
///
/// Present rather than absent because the question this audit answers is "will the run be blocked",
/// and a borrow that [`crate::formats::runstate`] will make is not a block. What the borrow *is* — and which
/// capture it came from — the stage prints on the line it uses it, where it cannot be mistaken for
/// the trace's own.
fn resolvable(trace: &Path, file: &str) -> bool {
    crate::formats::runstate::same_world(trace, file).is_ok()
}

/// A trace carries `procgenNodes` if any snapshot's `paths.json` does. Checked by reading rather
/// than by trusting the trace name: `-all` and `-all2` at the same seed and size disagree.
fn has_procgen_nodes(trace: &Path) -> bool {
    any_snapshot_file_contains(trace, "paths.json", "procgenNodes")
}

fn has_dumped_connects(trace: &Path) -> bool {
    any_snapshot_file_contains(trace, "landmarks.json", "\"pathConnects\"")
}

/// Whether any snapshot's `name` contains `needle`.
///
/// Stops at the first hit and reads raw bytes rather than parsing: a mature 4500 capture is ~12 GB
/// across 800+ files, and parsing every `paths.json` to answer a yes/no question is the mistake the
/// "trace collection is not an index" note records.
fn any_snapshot_file_contains(trace: &Path, name: &str, needle: &str) -> bool {
    let Ok(entries) = std::fs::read_dir(trace.join("snapshots")) else { return false };
    let mut dirs: Vec<_> = entries.flatten().map(|e| e.path()).collect();
    dirs.sort();
    for dir in dirs {
        let Ok(bytes) = std::fs::read(dir.join(name)) else { continue };
        if bytes.windows(needle.len()).any(|w| w == needle.as_bytes()) {
            return true;
        }
    }
    false
}

/// The header a scoring run prints before its first result.
pub fn report(trace: &Path) -> String {
    let capabilities = capabilities(trace);
    let missing: Vec<&Capability> = capabilities.iter().filter(|c| !c.present).collect();
    if missing.is_empty() {
        return format!("trace {} — carries everything a full run needs", trace.display());
    }
    let mut out = format!(
        "trace {} — {} of {} capabilities missing, so this run CANNOT be read as complete:\n",
        trace.display(),
        missing.len(),
        capabilities.len()
    );
    for capability in missing {
        out.push_str(&format!("  no {:<22} blocks {}\n", capability.name, capability.blocks));
    }
    out
}

#[cfg(test)]
mod tests;
