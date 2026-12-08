//! Turning a dump record into the prefab a stage spawns: rules resolved, gates it does not run
//! refused, and the folder listing it is drawn from.
//!
//! Split from the reader because the two answer different questions — the reader says what the
//! capture holds, this says what a *particular stage* may do with it.

use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use super::{read, AssetPrefab, AssetRules, RULE_KEYS};
use crate::formats::json::Value;
use crate::prefab::terrainmodifier::Modifier;

/// `Attribute.Find&lt;PathSequence&gt;(id) as PathSequencePowerline` — the **first** attribute, and
/// null unless it is the powerline subclass.
///
/// An older rules capture has no `pathSequences` key at all, which is not the same as a prefab with
/// no sequence: the alternation would silently stop happening. Distinguished by the key's presence.
fn sequence_rule(prefab: &AssetPrefab) -> Result<Option<SequenceRule>, String> {
    if !prefab.sequences_captured {
        return Ok(None);
    }
    let Some(first) = prefab.rule("pathSequences").first() else { return Ok(None) };
    if first.get("$type").and_then(Value::string) != Some("PathSequencePowerline") {
        return Ok(None);
    }
    match first.get("Rule").and_then(Value::string) {
        Some("Powerline") => Ok(Some(SequenceRule::Powerline)),
        Some("PowerlinePlatform") | None => Ok(Some(SequenceRule::PowerlinePlatform)),
        Some(other) => Err(format!("{}: unknown SequenceRule '{other}'", prefab.name)),
    }
}

/// `PathSequencePowerline.SequenceRule`. `None` on a prefab with no `PathSequencePowerline` — which
/// is what `Find<PathSequence>(id) as PathSequencePowerline` yields for both "no attribute at all"
/// and "a plain PathSequence", and the two behave identically in every branch that reads it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum SequenceRule {
    PowerlinePlatform,
    Powerline,
}

/// A prefab with its rules resolved, ready to spawn — the shape a stage actually walks.
pub(crate) struct LoadedPrefab {
    pub(crate) id: u32,
    pub(crate) name: String,
    pub(crate) local_rotation: [f32; 4],
    pub(crate) local_scale: [f32; 3],
    pub(crate) anchors: Vec<crate::prefab::terrainanchor::TerrainAnchor>,
    pub(crate) decor: Vec<crate::prefab::decor_component::DecorComponent>,
    pub(crate) modifiers: Vec<Modifier>,
    /// The texture-backed half of the prefab's terrain rules, applied *before* the modifiers —
    /// `World.SpawnPrefab`'s order. Empty for every decor prefab; the four power substations are
    /// the only ones in this tier that carry one.
    pub(crate) placements: Vec<crate::prefab::terrainplacement::TerrainPlacement>,
    pub(crate) sequence: Option<SequenceRule>,
}

/// `Prefab.Load(folder)`, resolved against a rules capture.
///
/// `evaluated` names the rule arrays the calling stage actually runs. Any *other* non-empty array
/// is an error rather than a silent pass: a gate the port skips turns a reject into an accept, and
/// the stage would then score as a wrong answer rather than as an unported one. `PlaceDecorUniform`
/// runs four gates that `PathList.SpawnObject` does not, so the set is per call path.
///
/// Members `config`'s prefab filter removes are dropped first, as `FindPrefabNames` does.
pub(crate) fn load_folder(
    rules: &AssetRules,
    folder: &str,
    use_probabilities: bool,
    evaluated: &[&str],
    config: &crate::runtime::config::WorldConfig,
) -> Result<Vec<LoadedPrefab>, String> {
    let full = if folder.starts_with("assets/") {
        folder.to_string()
    } else {
        format!("assets/bundled/prefabs/autospawn/{folder}")
    };

    rules
        .folder(&full, use_probabilities)?
        .into_iter()
        .filter(|prefab| config.allows(&full, &prefab.name))
        .map(|prefab| {
            for key in RULE_KEYS {
                if !evaluated.contains(&key) && !prefab.rule(key).is_empty() {
                    return Err(format!(
                        "{} carries {} {key}, which this stage does not evaluate — porting it \
                         without them would turn a reject into an accept",
                        prefab.name,
                        prefab.rule(key).len()
                    ));
                }
            }
            Ok(LoadedPrefab {
                id: prefab.id,
                name: prefab.name.clone(),
                local_rotation: prefab.local_rotation,
                local_scale: prefab.local_scale,
                anchors: crate::prefab::terrainanchor::read(prefab.rule("terrainAnchors"))?,
                decor: crate::prefab::decor_component::read(prefab.rule("decorComponents"))?,
                modifiers: crate::prefab::terrainmodifier::read_for(
                    prefab.rule("terrainModifiers"),
                    &prefab.name,
                )?,
                placements: crate::prefab::terrainplacement::read(prefab.rule("terrainPlacements"))
                    .map_err(|e| format!("{}: {e}", prefab.name))?,
                sequence: sequence_rule(prefab)?,
            })
        })
        .collect()
}

/// `assetrules.json` at `pinned` (`MAPX_ASSET_RULES`), beside the trace, or under the trace
/// collection.
///
/// The rules are static prefab data per build, so they pair with any world trace of that build — but
/// a rules capture is often not a sibling of the world capture it is scored against (they come from
/// different collections), which is why the pin exists. Siblings merge first-wins, the trace's own
/// procgen first ([`crate::formats::runstate::same_build_first`]).
/// Memoised on the trace and pin: nine stages in a `chain` walk ask for the identical merge, and the
/// merge reads and parses *every* sibling's `assetrules.json` rather than picking one. The dumps are committed captures, so the second answer is the first.
///
/// Merged once per key even when two threads ask together (`pipeline::prefetch` starts one ahead
/// of the walk): the second waits on the first. A failure is not kept, so each caller reports it.
pub(crate) fn locate(trace: &Path, pinned: Option<&Path>) -> Result<Arc<AssetRules>, String> {
    type Key = (std::path::PathBuf, Option<std::path::PathBuf>);
    type Slot = Arc<Mutex<Option<Arc<AssetRules>>>>;
    static MEMO: OnceLock<Mutex<Vec<(Key, Slot)>>> = OnceLock::new();
    let key: Key = (trace.to_path_buf(), pinned.map(Path::to_path_buf));
    let slot = {
        let mut memo = MEMO.get_or_init(|| Mutex::new(Vec::new())).lock().unwrap_or_else(PoisonError::into_inner);
        match memo.iter().find(|(k, _)| *k == key) {
            Some((_, slot)) => Arc::clone(slot),
            None => {
                let slot = Slot::default();
                memo.push((key, Arc::clone(&slot)));
                slot
            }
        }
    };
    // Held across the merge, which is what makes a concurrent caller wait rather than parse again.
    let mut rules = slot.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(hit) = rules.as_ref() {
        return Ok(Arc::clone(hit));
    }
    let merged = Arc::new(merge(trace, pinned)?);
    *rules = Some(Arc::clone(&merged));
    Ok(merged)
}

fn merge(trace: &Path, pinned: Option<&Path>) -> Result<AssetRules, String> {
    let mut candidates: Vec<std::path::PathBuf> = Vec::new();
    if let Some(path) = pinned {
        candidates.push(if path.is_dir() { path.join("assetrules.json") } else { path.to_path_buf() });
    }
    candidates.push(trace.join("assetrules.json"));
    if let Some(collection) = trace.parent() {
        if let Ok(entries) = std::fs::read_dir(collection) {
            let mut siblings: Vec<std::path::PathBuf> = entries
                .filter_map(|e| e.ok().map(|e| e.path().join("assetrules.json")))
                .filter(|p| p.exists())
                .collect();
            siblings.sort();
            crate::formats::runstate::same_build_first(trace, &mut siblings);
            candidates.extend(siblings);
        }
    }

    // Every capture is a partial dump, so the candidates are merged rather than chosen between —
    // returning the first misses a prefab sitting in a sibling.
    let mut merged: Option<AssetRules> = None;
    let mut seen: Vec<std::path::PathBuf> = Vec::new();
    for candidate in candidates.iter().filter(|p| p.exists()) {
        let key = std::fs::canonicalize(candidate).unwrap_or_else(|_| candidate.clone());
        if seen.contains(&key) {
            continue;
        }
        seen.push(key);
        let rules = read(candidate)?;
        match &mut merged {
            Some(base) => base.absorb(rules),
            None => merged = Some(rules),
        }
    }
    if let Some(merged) = merged {
        return Ok(merged);
    }
    Err(format!(
        "no assetrules.json beside or under {} and none at MAPX_ASSET_RULES — the object placers \
         need the prefab library's TerrainModifier and TerrainAnchor arrays; see CAPTURE-GAPS §6",
        trace.display()
    ))
}
