//! Scoring one chained stage against its capture, and patching the state from it.

use std::path::Path;

use worldgen::terrain::context::Context;
use worldgen::terrain::maps;
use worldgen::pipeline::Outcome;
use worldgen::stagekit::StageOut;

/// What a claim scored before it was folded into the state.
pub struct Compared {
    drift: Vec<String>,
    compared: usize,
    moved: usize,
    /// Bytes read off disk — the harness transfer `chain --profile` reports and the port does not
    /// pay. See `cli/chain/profile.rs`.
    pub io: u64,
    claimed: Vec<&'static str>,
}

/// Compare what the stage claimed against the capture.
///
/// Before the fold on purpose: once applied, a wrong layer is indistinguishable from a right one,
/// and the point of the walk is to name the first order that went wrong rather than to notice at the
/// end that the world is not the game's.
pub fn compare(produced: &StageOut, truth: &Path, input_dir: Option<&Path>) -> Compared {
    let mut found = Compared { drift: Vec::new(), compared: 0, moved: 0, io: 0, claimed: Vec::new() };
    for (name, ours, element) in claimed(produced) {
        found.claimed.push(name);
        let file = format!("{name}.bin");
        let Ok(expected) = std::fs::read(truth.join(&file)) else { continue };
        found.io += expected.len() as u64;
        found.compared += 1;
        // Did this layer change across the boundary at all? A stage whose -in and -out are
        // byte-identical scores an implementation that returns its input as bit-exact, so the pass
        // has to be labelled rather than counted.
        // Compared as slices, not as `Option<Vec<u8>>`: the equality form clones `expected` to build
        // the right-hand side, a spare copy of a whole layer per claim.
        let before = input_dir.and_then(|dir| std::fs::read(dir.join(&file)).ok());
        found.io += before.as_ref().map_or(0, |bytes| bytes.len() as u64);
        if before.as_deref() != Some(expected.as_slice()) {
            found.moved += 1;
        }
        if let Some(detail) = differs(&ours, &expected, element) {
            found.drift.push(format!("{name} {detail}"));
        }
    }
    // Paths, not just map layers. Some stages leave every layer byte-identical and
    // do all their work in the path dump — the whole rail chain is like this — so scoring maps
    // alone marks them as proving nothing when they are in fact the stages' only output.
    for (kind, ours) in &produced.paths {
        let Ok(truth_paths) = worldgen::stagekit::path::dump::read(truth, kind) else { continue };
        found.compared += 1;
        // The dump itself, not the parsed entries: `Entry` has no equality and the question here is
        // only whether the boundary moved at all.
        if input_dir.is_none_or(|dir| dump_differs(dir, truth)) {
            found.moved += 1;
        }
        if worldgen::stagekit::path::dump::diff(kind, ours, &truth_paths) > 0 {
            found.drift.push(format!("{kind} paths"));
        }
    }
    found
}

/// The verdict, once the claim is folded into `chained`.
pub fn verdict(found: Compared, chained: &Context, truth: &Path) -> Outcome {
    let stale = unclaimed_drift(chained, truth, &found.claimed);
    match (found.drift.is_empty(), found.compared, found.moved) {
        (_, 0, _) if stale.is_empty() => Outcome::Unscored,
        (false, ..) => Outcome::Drifted(found.drift.join(", ")),
        // Reported after a real drift, never instead of one: the stage's own claim is the more
        // specific fact, and a stale layer is usually its consequence.
        (true, ..) if !stale.is_empty() => Outcome::Stale(stale.join(", ")),
        (true, _, 0) => Outcome::Identity,
        (true, ..) => Outcome::Chained,
    }
}

/// Layers of the chained state that the stage did NOT claim and that disagree with the snapshot.
///
/// A layer absent from the capture is skipped rather than failed — `water` and `alpha` are
/// `MAPX_SNAPSHOT_FULL` only, and a trace without them must not report every order as stale.
fn unclaimed_drift(chained: &Context, truth: &Path, claimed_names: &[&str]) -> Vec<String> {
    let mut stale = Vec::new();
    let mut check = |name: &'static str, ours: Vec<u8>, element: usize| {
        if claimed_names.contains(&name) {
            return;
        }
        let Ok(expected) = std::fs::read(truth.join(format!("{name}.bin"))) else { return };
        if let Some(detail) = differs(&ours, &expected, element) {
            stale.push(format!("{name} {detail}"));
        }
    };
    check("height", maps::to_bytes_i16(&chained.height), 2);
    check("topology", chained.topology.iter().flat_map(|v| v.to_le_bytes()).collect(), 4);
    check("biome", chained.biome.to_vec(), 1);
    check("splat", chained.splat.clone(), 1);
    if let Some(water) = &chained.water {
        check("water", maps::to_bytes_i16(water), 2);
    }
    if let Some(alpha) = &chained.alpha {
        check("alpha", alpha.clone(), 1);
    }
    if let Some(placement) = &chained.placement {
        check("placement", placement.iter().map(|&b| u8::from(b)).collect(), 1);
    }
    stale
}

/// Advance the state across a stage by loading the capture's own `-out`.
///
/// Layers the snapshot does not carry keep their chained value rather than reverting to absent:
/// `water` and `alpha` are only captured under `MAPX_SNAPSHOT_FULL`, and dropping them here would
/// break every later stage that reads them for a reason that has nothing to do with the port.
pub fn patch(chained: &mut Context, size: u32, position_y: f32, truth: Option<&Path>) -> Outcome {
    let Some(truth) = truth else {
        return Outcome::Failed("unported, and no -out snapshot to patch from".into());
    };
    match Context::load(size, position_y, truth) {
        Err(message) => Outcome::Failed(message),
        Ok(loaded) => {
            chained.height = loaded.height;
            chained.topology = loaded.topology;
            chained.biome = loaded.biome;
            chained.splat = loaded.splat;
            chained.placement = loaded.placement.or(chained.placement.take());
            chained.water = loaded.water.or(chained.water.take());
            chained.alpha = loaded.alpha.or(chained.alpha.take());
            Outcome::Patched
        }
    }
}

/// The layers a stage claimed, as bytes, ready to compare against the capture's `.bin` files.
fn claimed(out: &StageOut) -> Vec<(&'static str, Vec<u8>, usize)> {
    let mut rows: Vec<(&'static str, Vec<u8>, usize)> = Vec::new();
    if let Some(height) = &out.height {
        rows.push(("height", maps::to_bytes_i16(height), 2));
    }
    if let Some(water) = &out.water {
        rows.push(("water", maps::to_bytes_i16(water), 2));
    }
    if let Some(topology) = &out.topology {
        rows.push(("topology", topology.iter().flat_map(|v| v.to_le_bytes()).collect(), 4));
    }
    if let Some(biome) = &out.biome {
        rows.push(("biome", biome.clone(), 1));
    }
    if let Some(splat) = &out.splat {
        rows.push(("splat", splat.clone(), 1));
    }
    if let Some(alpha) = &out.alpha {
        rows.push(("alpha", alpha.clone(), 1));
    }
    if let Some(placement) = &out.placement {
        rows.push(("placement", placement.iter().map(|&b| u8::from(b)).collect(), 1));
    }
    rows
}

/// Whether the path dump moved across a boundary — both halves, since an inline `paths.json`
/// carries the nodes and a split one keeps them in `paths.bin`.
fn dump_differs(input_dir: &Path, truth: &Path) -> bool {
    ["paths.json", "paths.bin"]
        .iter()
        .any(|name| std::fs::read(input_dir.join(name)).ok() != std::fs::read(truth.join(name)).ok())
}

/// How two layers differ, as a phrase, or `None` when they do not.
///
/// Counted in elements rather than bytes: one wrong `i16` height is one cell, and reporting it as
/// two bytes invites reading a two-cell miss into it.
pub(super) fn differs(ours: &[u8], expected: &[u8], element: usize) -> Option<String> {
    if ours == expected {
        return None;
    }
    if ours.len() != expected.len() {
        return Some(format!("length {} vs {}", ours.len(), expected.len()));
    }
    let cells = ours
        .chunks_exact(element)
        .zip(expected.chunks_exact(element))
        .filter(|(a, b)| a != b)
        .count();
    let first = ours
        .chunks_exact(element)
        .zip(expected.chunks_exact(element))
        .position(|(a, b)| a != b)
        .unwrap_or(0);
    Some(format!("{cells} cells, first at {first}"))
}
