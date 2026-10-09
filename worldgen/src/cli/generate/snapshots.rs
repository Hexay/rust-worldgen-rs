//! `generate --snapshots DIR`: the capture as an oracle for a trace-free walk — whether a refusal
//! is harmless, and which stage's output first leaves the game.

use std::path::{Path, PathBuf};

use worldgen::terrain::context::Context;
use worldgen::stagekit::path::PathList;
use worldgen::pipeline::Record;

use crate::cli::args::Args;

/// This stage's snapshot directory, matched on class and the *nearest* number at or after its order.
///
/// Not `{order:03}-{class}`, though that would work here: the nearest match is equivalent on this
/// corpus and tolerant of a trace where the two do drift.
///
/// A class repeats (many `PlaceMonuments` instances), so the class alone cannot identify the
/// directory; the order still orders them, it just does not name them.
fn snapshot_for(root: &Path, record: &Record) -> Option<PathBuf> {
    let suffix = format!("-{}", record.class);
    let mut best: Option<(u32, PathBuf)> = None;
    for entry in std::fs::read_dir(root).ok()?.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(number) = name.split('-').next().and_then(|n| n.parse::<u32>().ok()) else {
            continue;
        };
        // `-in` is the state *before* the stage; this compares what it produced.
        if !name.ends_with(&suffix) || number < record.order {
            continue;
        }
        if best.as_ref().is_none_or(|(at, _)| number < *at) {
            best = Some((number, entry.path()));
        }
    }
    best.map(|(_, path)| path)
}

/// A snapshot directory that may be a dedup pointer, resolved to the one holding the layers.
///
/// The probe writes `same-as.txt` naming another directory instead of a second copy of 9 MB of
/// identical layers. The pointer is only sound when the capture snapshotted **every** stage — a
/// sparse list lets it span the stages that were skipped, so the named directory is then some
/// earlier state rather than this stage's input. `MAPX_SNAPSHOT='*'` is the condition; see the
/// `snapshot-dedup-is-unsound-when-sparse` note. Callers use this to prove a stage did *nothing*, so
/// a pointer that reaches too far back would only ever make the boundaries differ and lose the proof
/// — it cannot manufacture a false "unchanged".
fn resolve_snapshot(dir: &Path) -> Option<PathBuf> {
    let mut at = dir.to_path_buf();
    // A pointer chain is not something the probe writes, so anything past one hop is corruption.
    for _ in 0..4 {
        let marker = at.join("same-as.txt");
        let Ok(text) = std::fs::read_to_string(&marker) else { return Some(at) };
        let target = at.parent()?.join(text.trim());
        if !target.is_dir() {
            return None;
        }
        at = target;
    }
    None
}

/// Why a refusal at this order is harmless, or `None` if nothing proves that it is.
///
/// The test is the game's own pair of boundaries: `NNN-Class-in` against `NNN-Class`. If the game
/// left every layer byte-identical across the order, a port that declines to run there emits the
/// same bytes as one that runs correctly, and the only thing lost is a test. Without a snapshot pair
/// there is no evidence either way, and a refusal stays a refusal.
///
/// Deliberately **not** `addPrefab == 0`: a mesh stage adds no prefab and still writes layers, so
/// that number would clear `GenerateRailMeshes` on a world that has rails. The boundary pair asks
/// the question the emitted map actually depends on.
pub fn idle(args: &Args, record: &Record) -> Option<String> {
    let root = args.snapshots.as_ref()?;
    let out = snapshot_for(root, record)?;
    let input = out.with_file_name(format!("{}-in", out.file_name()?.to_string_lossy()));
    if !input.is_dir() {
        return None;
    }
    let input = resolve_snapshot(&input)?;

    let out_layers = resolve_snapshot(&out)?;
    let before = Context::load(args.size, args.position_y, &input).ok()?;
    let after = Context::load(args.size, args.position_y, &out_layers).ok()?;
    // The layers are not the whole boundary: `AddPrefab` and the path builders write these three
    // side files and touch no map, so comparing only the layers would clear a stage that spawned a
    // monument. Absent on one side and present on the other counts as a difference.
    let side = |dir: &Path, file: &str| std::fs::read(dir.join(file)).ok();
    let same_side = ["landmarks.json", "paths.json", "paths.bin"]
        .iter()
        .all(|file| side(&input, file) == side(&out_layers, file));

    let unchanged = same_side
        && before.height == after.height
        && before.topology == after.topology
        && before.splat == after.splat
        && before.biome == after.biome
        && before.alpha == after.alpha
        && before.water == after.water
        && before.placement == after.placement;
    unchanged.then(|| {
        format!(
            "the game's own {} boundary is byte-identical across this order, so it did nothing here \
             either",
            out.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
        )
    })
}

/// The first layer whose bytes differ from this stage's capture snapshot, if any.
///
/// Every stage in this port is individually bit-exact against a capture, so each is right *given
/// right input*. Under `generate` the inputs are derived, and one divergence then compounds into
/// every stage after it, which is why a whole-map percentage at the end names nothing. This answers
/// the only question that localises it: **which stage's output first differs?**
///
/// A stage with no snapshot is skipped rather than reported: the corpus does not snapshot every
/// order, and a missing file is an absent oracle, not a mismatch.
pub fn diverged(
    args: &Args,
    record: &Record,
    state: &Context,
    accumulated: &[(&'static str, Vec<PathList>)],
) -> Option<String> {
    let root = args.snapshots.as_ref()?;
    let dir = snapshot_for(root, record)?;

    // Paths before layers, because a path-producing stage writes no layer at all: a route that
    // diverges in `GenerateRoadLayout` is otherwise invisible until `GenerateRoadTopology` consumes
    // it, which names the consumer instead of the producer.
    for (kind, ours) in accumulated {
        let Ok(truth) = worldgen::stagekit::path::dump::read(&dir, kind) else { continue };
        if truth.is_empty() && ours.is_empty() {
            continue;
        }
        if worldgen::stagekit::path::dump::diff(kind, ours, &truth) > 0 {
            return Some(format!("{kind}: {} ours against {} in the capture", ours.len(), truth.len()));
        }
    }
    // Through `Context::load`, so the snapshot is decoded by the same readers every other command
    // uses rather than a second transcription of the byte order.
    let theirs = Context::load(args.size, args.position_y, &dir).ok()?;

    // Every differing layer, not just the first, or a stage writing several layers hides its later
    // ones behind the earliest. The last three are Option, and absent on either
    // side means the capture did not record them — never that they agree. Placement is compared
    // because `costmap::rail` reads it: a placement divergence is invisible in the other layers and
    // resurfaces as a wrong route in a later stage, naming the consumer instead of the producer.
    let layers = [
        ("height", layer_diff(&state.height, &theirs.height)),
        ("topology", layer_diff(&state.topology, &theirs.topology)),
        ("splat", layer_diff(&state.splat, &theirs.splat)),
        ("biome", layer_diff(&state.biome, &theirs.biome)),
        ("placement", optional_diff(&state.placement, &theirs.placement)),
        ("water", optional_diff(&state.water, &theirs.water)),
        ("alpha", optional_diff(&state.alpha, &theirs.alpha)),
    ];
    let differing: Vec<String> = layers
        .into_iter()
        .filter_map(|(name, found)| {
            let (differing, total, at) = found?;
            Some(format!(
                "{name}: {differing} of {total} differ ({:.4}%), first at element {at}",
                differing as f64 * 100.0 / total.max(1) as f64
            ))
        })
        .collect();
    (!differing.is_empty()).then(|| differing.join("; "))
}

/// `(differing, total, first)` for a pair of layers, or `None` when the lengths disagree or they match.
fn layer_diff<T: PartialEq>(ours: &[T], theirs: &[T]) -> Option<(usize, usize, usize)> {
    if ours.len() != theirs.len() {
        return None;
    }
    let differing = ours.iter().zip(theirs).filter(|(a, b)| a != b).count();
    let at = ours.iter().zip(theirs).position(|(a, b)| a != b)?;
    Some((differing, ours.len(), at))
}

/// `(differing, total, first)` for a pair of optional layers, or `None` when either side is absent,
/// the lengths disagree, or they match.
fn optional_diff<T: PartialEq>(
    ours: &Option<Vec<T>>,
    theirs: &Option<Vec<T>>,
) -> Option<(usize, usize, usize)> {
    layer_diff(ours.as_ref()?, theirs.as_ref()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_absent_layer_is_not_a_match() {
        // The failure this guards is a false GREEN: skipping must never be reported as agreement,
        // so both directions of absence return None rather than Some(0 differing).
        assert_eq!(optional_diff(&Some(vec![1u8]), &None::<Vec<u8>>), None);
        assert_eq!(optional_diff(&None::<Vec<u8>>, &Some(vec![1u8])), None);
        assert_eq!(optional_diff(&None::<Vec<u8>>, &None::<Vec<u8>>), None);
    }

    #[test]
    fn a_length_mismatch_is_skipped_rather_than_counted() {
        assert_eq!(optional_diff(&Some(vec![1u8, 2]), &Some(vec![1u8])), None);
    }

    #[test]
    fn a_difference_reports_count_total_and_first() {
        assert_eq!(optional_diff(&Some(vec![1u8, 2, 3]), &Some(vec![1, 9, 8])), Some((2, 3, 1)));
        assert_eq!(optional_diff(&Some(vec![true, false]), &Some(vec![true, false])), None);
    }
}
