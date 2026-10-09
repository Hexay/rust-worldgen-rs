//! Check 3: every layer and prefab taken from the capture must rebuild the file exactly.

use std::path::{Path, PathBuf};

use worldgen::formats::mapfile::{self, Map};

use super::diff;

/// The highest-order snapshot in a trace — the layers as they stood when `GenerateTextures` ran.
fn final_snapshot(trace: &Path) -> Option<PathBuf> {
    let root = trace.join("snapshots");
    let root = if root.is_dir() { root } else { trace.to_path_buf() };
    let mut dirs: Vec<(u32, PathBuf)> = std::fs::read_dir(&root)
        .ok()?
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .filter_map(|path| {
            let name = path.file_name()?.to_str()?;
            if name.ends_with("-in") {
                return None;
            }
            Some((name.split('-').next()?.parse().ok()?, path))
        })
        .collect();
    dirs.sort();
    let (_, dir) = dirs.pop()?;
    // Deduplicated snapshots point at the directory that holds the bytes.
    match std::fs::read_to_string(dir.join("same-as.txt")) {
        Ok(target) if !target.trim().is_empty() => Some(root.join(target.trim())),
        _ => Some(dir),
    }
}

/// Replaces every layer in the container with the capture's own bytes, then re-serialises. The
/// capture holds each layer twice — `layers/` at the trace root is the final set, the snapshot
/// directory is the per-stage boundary — and `layers/` is the one that includes `terrain`.
///
/// The prefabs are substituted too, from `prefabs.json`. That is what earns `prefabs.json` the right
/// to be used as an oracle anywhere else: `WorldSerialization.AddPrefab` appends to the very list
/// this file is written from, so the two are the same records or the rebuild stops being exact — and
/// a stage scored against a dump nobody has checked against the file is a guess.
pub(super) fn rebuild(bytes: &[u8], map: &Map, trace: &Path) -> (usize, Map) {
    let snapshot = final_snapshot(trace);
    let mut rebuilt = map.clone();
    let mut failures = 0;
    failures += rebuild_prefabs(&mut rebuilt, trace);

    for layer in &mut rebuilt.world.maps {
        let file = format!("{}.bin", layer.name);
        let from_layers = std::fs::read(trace.join("layers").join(&file));
        let from_snapshot = snapshot.as_ref().and_then(|dir| std::fs::read(dir.join(&file)).ok());
        let Some(captured) = from_layers.ok().or(from_snapshot) else {
            println!("  layer {:16} NOT IN THE CAPTURE ({file})", layer.name);
            failures += 1;
            continue;
        };
        failures += diff(&format!("layer {}", layer.name), &layer.data, &captured);
        layer.data = captured;
    }
    failures += diff("rebuild from capture", bytes, &mapfile::write(&rebuilt, worldgen::runtime::par::Par::new(0)));
    (failures, rebuilt)
}

/// The prefab section from `prefabs.json`, compared record by record before it is substituted.
///
/// A trace without one is skipped rather than failed: `layers/` is written by every capture and this
/// dump is not, so requiring it would turn the layer check off for the older half of the corpus.
fn rebuild_prefabs(rebuilt: &mut Map, trace: &Path) -> usize {
    let dumped = match worldgen::formats::addprefab::read(trace) {
        Ok(dumped) => dumped,
        Err(error) => {
            println!("  prefabs                not compared — {error}");
            return 0;
        }
    };
    let theirs: Vec<worldgen::formats::addprefab::Added> =
        rebuilt.world.prefabs.iter().map(worldgen::formats::addprefab::Added::from_map).collect();

    // Per category as well as in total, so a dump that holds the right number of records under the
    // wrong labels cannot pass on the count alone.
    let mut failures = 0;
    if dumped.len() != theirs.len() {
        println!("  prefabs                COUNT {} dumped, the .map holds {}", dumped.len(), theirs.len());
        failures += 1;
    }
    for (category, _) in worldgen::formats::addprefab::categories(&theirs) {
        failures += worldgen::formats::addprefab::diff(
            &category,
            &worldgen::formats::addprefab::of_category(&dumped, &category),
            &worldgen::formats::addprefab::of_category(&theirs, &category),
            // The comparand came out of the `.map`, which cannot carry the sign of a zero at all.
            worldgen::formats::addprefab::Fidelity::Serialised,
        );
    }
    rebuilt.world.prefabs = dumped.iter().map(worldgen::formats::addprefab::Added::to_map).collect();
    failures
}
