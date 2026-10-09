use std::path::Path;

use crate::formats::json::Value;
use crate::stagekit::placer::{Placed, Prefab};

/// The port's placements against `prefabs.json` — every `World.AddPrefab` the game made, in call
/// order, with its position. This is the only non-vacuous oracle at size 1000, where three of the
/// four instances place nothing and leave every captured layer byte-identical, so the layer diff
/// there proves only that the port also wrote nothing.
///
/// `prefabs.json` records prefab ids, not stage orders, and two of the four instances load
/// `decor/v3_rock_formations_large` — so this stage's block starts at an unknown offset inside the
/// folder's run. The offset is *searched* rather than assumed; a walk that placed the wrong prefabs
/// or the wrong positions matches at no offset at all. Positions compare by `to_bits`.
///
/// Printed, not asserted: the runner's verdict stays the layer diff.
pub(super) fn score_placements(trace: &Path, folder: &str, prefabs: &[Prefab], ours: &[Placed]) {
    let path = trace.join("prefabs.json");
    let Ok(text) = std::fs::read_to_string(&path) else {
        crate::say!("  placements  no prefabs.json — not scored");
        return;
    };
    let Ok(root) = crate::formats::json::parse(&text) else {
        crate::say!("  placements  {}: did not parse", path.display());
        return;
    };

    let ids: std::collections::HashMap<u32, usize> =
        prefabs.iter().enumerate().map(|(i, p)| (p.id, i)).collect();
    let theirs: Vec<(u32, [f32; 3])> = root
        .array()
        .iter()
        .filter(|e| e.get("category").and_then(Value::string) == Some("Decor"))
        .filter_map(|e| {
            let id = e.get("id").and_then(Value::i64)? as u32;
            ids.contains_key(&id).then(|| {
                (id, e.get("position").and_then(Value::vec3).unwrap_or([f32::NAN; 3]))
            })
        })
        .collect();

    if ours.len() > theirs.len() {
        crate::say!(
            "  placements  {} placed but only {} {folder} entries exist in the whole run — over-placed",
            ours.len(),
            theirs.len()
        );
        return;
    }
    if ours.is_empty() {
        crate::say!(
            "  placements  none placed; {} {folder} entries across every stage that loads it",
            theirs.len()
        );
        return;
    }

    let matches = |offset: usize| {
        ours.iter().zip(&theirs[offset..]).all(|(p, (id, pos))| {
            prefabs[p.prefab].id == *id
                && [p.pos.x, p.pos.y, p.pos.z]
                    .iter()
                    .zip(pos)
                    .all(|(a, b)| a.to_bits() == b.to_bits())
        })
    };
    match (0..=theirs.len() - ours.len()).find(|&offset| matches(offset)) {
        Some(offset) => crate::say!(
            "  placements  all {} exact (id and position bits) at offset {offset} of {} {folder} entries",
            ours.len(),
            theirs.len()
        ),
        None => crate::say!(
            "  placements  {} placed and NO offset in the {} {folder} entries matches — the walk is wrong",
            ours.len(),
            theirs.len()
        ),
    }
}
