//! Locating a stage's snapshot directory under a trace's `snapshots/`.

use std::fs;
use std::path::{Path, PathBuf};

/// Finds `<order>-<StageClass>/` under a trace's `snapshots/`, or accepts a directory that already
/// holds the `.bin` files. Stage order shifts between builds, so it is never hardcoded.
pub fn snapshot_dir(root: &Path, stage: &str) -> Option<PathBuf> {
    if root.join("height.bin").exists() {
        return Some(root.to_path_buf());
    }

    let mut matches: Vec<PathBuf> = fs::read_dir(root)
        .ok()?
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .map(|name| name.ends_with(stage))
                .unwrap_or(false)
        })
        .collect();
    matches.sort();
    matches.pop().map(|dir| follow_alias(root, dir))
}

/// `MAPX_SNAPSHOT_DEDUP=1` writes a deduplicated `-in` boundary as a `same-as.txt` naming the
/// previous stage's output directory rather than copying bytes that are identical to it.
pub(crate) fn follow_alias(root: &Path, dir: PathBuf) -> PathBuf {
    match fs::read_to_string(dir.join("same-as.txt")) {
        Ok(target) if !target.trim().is_empty() => root.join(target.trim()),
        _ => dir,
    }
}

/// The snapshot written immediately before `stage` — the input a stage's port must start from,
/// since earlier stages in the pipeline are not necessarily ported yet.
pub fn snapshot_before(root: &Path, stage: &str) -> Option<PathBuf> {
    let target = snapshot_dir(root, stage)?;
    let target_name = target.file_name()?.to_str()?.to_string();

    let mut earlier: Vec<PathBuf> = fs::read_dir(root)
        .ok()?
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_dir()
                && path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .map(|name| order_of(name) < order_of(&target_name))
                    .unwrap_or(false)
        })
        .collect();
    earlier.sort_by_key(|path| {
        order_of(path.file_name().and_then(|n| n.to_str()).unwrap_or(""))
    });
    earlier.pop().map(|dir| follow_alias(root, dir))
}

fn order_of(dir_name: &str) -> u32 {
    dir_name
        .split('-')
        .next()
        .and_then(|prefix| prefix.parse().ok())
        .unwrap_or(u32::MAX)
}
