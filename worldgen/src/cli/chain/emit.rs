//! `chain --truth MAP`: substitute the walk's own records into the game's `.map` and require the
//! bytes back.

use std::path::Path;

use worldgen::formats::addprefab::{self, Added, Fidelity};
use worldgen::formats::mapfile::Map;
use worldgen::pipeline::{emit, Walk};

/// Substitute the CHAINED layers into a reference `.map` and require the bytes back.
///
/// `mapfile --trace` already proves the writer by substituting the CAPTURE's layers; this is the
/// same check with the port's own output, which is the difference between "we can emit a .map" and
/// "we can emit THIS map". Everything the reference still supplies is named in the output, because
/// each one is a piece of `seed -> .map` that is not done yet:
///
///   * any prefab category no ported stage claims, and the path `hierarchy` — see `emit_prefabs`
///     and `emit_paths`, both of which name what they took from the reference.
///   * `timestamp_ms` — `DateTimeOffset.Now` at save time. Not derivable from a seed at all; a
///     byte-exact rebuild has to be told it.
pub fn emit_map(walk: Walk, trace: &Path, reference: &Path, out: Option<&Path>) -> usize {
    let Ok(bytes) = std::fs::read(reference) else {
        println!("\n  emit: cannot read reference {}", reference.display());
        return 1;
    };
    let reference_map = match worldgen::formats::mapfile::read(&bytes) {
        Ok(map) => map,
        Err(error) => {
            println!("\n  emit: {} is not a .map: {error}", reference.display());
            return 1;
        }
    };

    let Some(terrain) = walk.terrain_layer else {
        println!("\n  emit: the walk never reached GenerateTerrainMesh, so there is no terrain layer");
        return 1;
    };
    let ours = emit::layers(&walk.state, Some(terrain));

    let mut emitted = reference_map.clone();
    let mut failures = 0;
    for layer in &mut emitted.world.maps {
        let Some((_, ours)) = ours.iter().find(|(name, _)| *name == layer.name) else {
            println!("  emit: {} is in the .map and not in the chain", layer.name);
            failures += 1;
            continue;
        };
        if ours.is_empty() {
            println!("  emit: {:10} the chain produced no bytes for it", layer.name);
            failures += 1;
            continue;
        }
        if ours != &layer.data {
            let at = ours.iter().zip(&layer.data).position(|(a, b)| a != b);
            println!(
                "  emit: {:10} DIFFERS from the game's ({} vs {} bytes, first at {:?})",
                layer.name,
                ours.len(),
                layer.data.len(),
                at
            );
            failures += 1;
        }
        layer.data = ours.clone();
    }

    failures += emit_paths(&mut emitted, &walk.paths, trace);
    let borrowed_prefabs = emit_prefabs(&mut emitted, &walk.prefabs, &mut failures);

    let rebuilt = worldgen::formats::mapfile::write(&emitted, worldgen::runtime::par::Par::new(0));
    if rebuilt == bytes {
        println!("\n  emit: BYTE-IDENTICAL to {}", reference.display());
    } else {
        println!("\n  emit: {} bytes vs the game's {}", rebuilt.len(), bytes.len());
        failures += 1;
    }
    println!(
        "  emit: still borrowed from the reference — {}, path hierarchy, timestamp_ms {}",
        if borrowed_prefabs.is_empty() {
            "no prefabs".to_string()
        } else {
            format!("prefabs {}", borrowed_prefabs.join(", "))
        },
        emitted.timestamp_ms
    );
    if let Some(out) = out {
        match std::fs::write(out, &rebuilt) {
            Ok(()) => println!("  emit: wrote {}", out.display()),
            Err(error) => {
                println!("  emit: cannot write {}: {error}", out.display());
                failures += 1;
            }
        }
    }
    failures
}

/// Replace the reference's prefab records with the chain's own, matched **per category**.
///
/// Per category rather than per index because coverage is partial: an unported placer drops its own
/// records and shifts every later index in the flat list, so a positional substitution over the whole
/// section would misalign the moment one stage is patched. Within a category no unported stage writes
/// to, the order is exactly the walk's — `Serialization.AddPrefab` appends, and the walk visits the
/// stages in the order the game ran them.
///
/// A category the chain claims nothing for keeps the reference's records and is named in the return,
/// so a clean emit cannot be read as a complete one. A category it claims the *wrong number* of is a
/// failure and keeps the reference's too: substituting a short list would shift the file's own order.
///
/// Returns the categories still taken from the reference, with counts.
fn emit_prefabs(emitted: &mut Map, ours: &[Added], failures: &mut usize) -> Vec<String> {
    if emitted.world.prefabs.is_empty() {
        return Vec::new();
    }
    let theirs: Vec<Added> = emitted.world.prefabs.iter().map(Added::from_map).collect();

    let mut borrowed = Vec::new();
    let mut mine: Vec<(String, Vec<&Added>)> = Vec::new();
    for (category, count) in addprefab::categories(&theirs) {
        let claimed = addprefab::of_category(ours, &category);
        if claimed.is_empty() {
            borrowed.push(format!("{count} {category}"));
            continue;
        }
        // The `.map` is the comparand and it cannot record the sign of a zero — see
        // `addprefab::Fidelity`. `prefabs.json` can, and the placer stages score against that.
        if addprefab::diff(&category, &claimed, &addprefab::of_category(&theirs, &category), Fidelity::Serialised) > 0
        {
            *failures += 1;
            borrowed.push(format!("{count} {category} (the chain's disagree)"));
            continue;
        }
        mine.push((category, claimed));
    }
    // A category the port produced that the file does not hold at all. Not a substitution problem —
    // it means a stage spawned something the game did not.
    for (category, count) in addprefab::categories(ours) {
        if !theirs.iter().any(|a| a.category == category) {
            println!("  emit: prefab {category:12} the chain claimed {count} and the .map holds none");
            *failures += 1;
        }
    }

    let mut cursors: Vec<usize> = vec![0; mine.len()];
    let mut rebuilt = Vec::with_capacity(theirs.len());
    for reference in &emitted.world.prefabs {
        match mine.iter().position(|(category, _)| *category == reference.category) {
            Some(slot) => {
                let record = mine[slot].1[cursors[slot]];
                cursors[slot] += 1;
                rebuilt.push(record.to_map());
            }
            None => rebuilt.push(reference.clone()),
        }
    }
    emitted.world.prefabs = rebuilt;
    borrowed
}

/// Replace the reference's paths with the chain's own, matched by name.
///
/// Matched by NAME rather than by position because `World.AddPath` order is not something the walk
/// observes: the file holds `Road 0`, `Road 1`, `Powerline 0` and no rivers or rails, so the port
/// generates strictly more paths than the map keeps and only the file can say which ones and in what
/// order. A name the chain cannot supply is a failure, not a silent fallback to the game's copy.
///
/// `hierarchy` is taken from the run-level dump: per-boundary `paths.json` omits it — see
/// `path::dump::hierarchy_by_name` and CAPTURE-GAPS §"Snapshots does not write hierarchy".
fn emit_paths(
    emitted: &mut Map,
    accumulated: &[(&'static str, Vec<worldgen::stagekit::path::PathList>)],
    trace: &Path,
) -> usize {
    if emitted.world.paths.is_empty() {
        return 0;
    }
    let hierarchy = worldgen::stagekit::path::dump::hierarchy_by_name(trace);
    let ours: Vec<&worldgen::stagekit::path::PathList> =
        accumulated.iter().flat_map(|(_, lists)| lists.iter()).collect();

    let mut failures = 0;
    let mut rebuilt = Vec::with_capacity(emitted.world.paths.len());
    for reference in &emitted.world.paths {
        let Some(list) = ours.iter().find(|list| list.name == reference.name) else {
            println!("  emit: path {:14} the chain produced no path of that name", reference.name);
            failures += 1;
            rebuilt.push(reference.clone());
            continue;
        };
        let mut ours = emit::path_data(list);
        ours.hierarchy = match &hierarchy {
            Ok(by_name) => by_name.get(&list.name).copied().unwrap_or(reference.hierarchy),
            Err(_) => reference.hierarchy,
        };
        if ours.nodes.len() != reference.nodes.len() {
            println!(
                "  emit: path {:14} {} nodes vs the game's {}",
                ours.name,
                ours.nodes.len(),
                reference.nodes.len()
            );
            failures += 1;
        } else if let Some(at) = ours.nodes.iter().zip(&reference.nodes).position(|(a, b)| a != b) {
            println!("  emit: path {:14} node {at} differs", ours.name);
            failures += 1;
        }
        // Keep the name spelled as the file spells it; a differing name is a different path and
        // would have failed the lookup above.
        ours.name.clone_from(&reference.name);
        rebuilt.push(ours);
    }
    emitted.world.paths = rebuilt;
    failures
}
