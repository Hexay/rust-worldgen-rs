//! Reading `assetrules.json` — the placement rules for every prefab a run loads.
//!
//! `monuments.json` answers for the folders a monument placer names and for nothing else, which
//! left the object placers and the dungeon folders with no data at all. `probe/AssetRuleSweep.cs`
//! hooks the `Prefab` constructor instead, so one capture covers whatever the run touched; see
//! CAPTURE-GAPS §6.
//!
//! Rules are static per prefab, so this is read from a rules trace and paired with a world trace
//! from another run — exactly as `stagekit/monument/connects.rs` already does for `monuments.json`.
//!
//! Attribute records are kept as raw [`Value`]s except for the ones a stage actually evaluates,
//! which are resolved into typed structs here. A gate that is not ported yet is therefore visible
//! as data rather than silently absent.

use std::collections::BTreeMap;
use std::path::Path;

use crate::formats::json::{self, Value};

pub(crate) struct AssetPrefab {
    pub(crate) id: u32,
    /// The asset path, lowercased by `FindPrefabNames` — the key the folder listings use.
    pub(crate) name: String,
    pub(crate) local_rotation: [f32; 4],
    pub(crate) local_scale: [f32; 3],
    /// Every rule array, keyed by the dump's field name — including `terrainModifiers`, which is
    /// resolved in [`load_folder`] rather than here. A whole-run dump carries prefabs no ported
    /// stage loads, several of which write the alpha or placement map; resolving eagerly would
    /// make one unported modifier kind on `powerplant_1` fail every stage that reads the file.
    pub(crate) rules: BTreeMap<String, Vec<Value>>,
    /// Whether the capture carried a `pathSequences` array for this prefab at all. A capture made
    /// before it was swept reads as "no sequence", which is a different world.
    pub(crate) sequences_captured: bool,
}

impl AssetPrefab {
    pub(crate) fn rule(&self, key: &str) -> &[Value] {
        self.rules.get(key).map(Vec::as_slice).unwrap_or(&[])
    }
}

/// One `FindPrefabNames` result — the array `Prefab.Load` builds and `GetRandom` indexes.
pub(crate) struct FolderListing {
    pub(crate) folder: String,
    pub(crate) use_probabilities: bool,
    pub(crate) names: Vec<String>,
}

pub(crate) struct AssetRules {
    pub(crate) prefabs: Vec<AssetPrefab>,
    pub(crate) folders: Vec<FolderListing>,
    /// True when the sweep hit its prefab cap, so an absent prefab may be a truncation rather than
    /// a prefab the run never loaded.
    pub(crate) capped: bool,
    /// [`Self::by_id`]'s answers — the first prefab per id, in `prefabs` order. Built on first use
    /// and dropped by [`Self::absorb`], the only thing that grows `prefabs`. Stages ask it once per
    /// spawn over tens of thousands of spawns, and a linear scan made that millions of compares.
    pub(crate) index: std::sync::OnceLock<std::collections::HashMap<u32, usize>>,
}

/// The gates a stage may or may not evaluate. `terrainModifiers` is not among them — it is not a
/// gate but the write itself, and every stage here performs it.
const RULE_KEYS: [&str; 7] = [
    "terrainFilters",
    "terrainAnchors",
    "terrainChecks",
    "terrainPlacements",
    "waterChecks",
    "decorComponents",
    "environmentVolumeChecks",
];

impl AssetRules {
    pub(crate) fn by_id(&self, id: u32) -> Option<&AssetPrefab> {
        let index = self.index.get_or_init(|| {
            let mut index = std::collections::HashMap::with_capacity(self.prefabs.len());
            for (at, prefab) in self.prefabs.iter().enumerate() {
                index.entry(prefab.id).or_insert(at);
            }
            index
        });
        index.get(&id).map(|&at| &self.prefabs[at])
    }

    pub(crate) fn by_name(&self, name: &str) -> Option<&AssetPrefab> {
        self.prefabs.iter().find(|p| p.name.eq_ignore_ascii_case(name))
    }

    /// The prefabs a folder resolves to, in `Prefab.Load` order and with multiplicity — the array
    /// `prefabs.GetRandom(ref seed)` indexes, so its length is part of the RNG stream.
    ///
    /// `folder` is spelled as the stage spells it, without the `assets/bundled/prefabs/autospawn/`
    /// prefix and without a trailing slash, which is how `FindPrefabNames` normalises it.
    pub(crate) fn folder(&self, folder: &str, use_probabilities: bool) -> Result<Vec<&AssetPrefab>, String> {
        let key = folder.trim_end_matches('/').to_lowercase();
        let listing = self
            .folders
            .iter()
            .find(|f| f.folder == key && f.use_probabilities == use_probabilities)
            .ok_or_else(|| format!("no folder listing for '{key}' in the rules capture"))?;

        listing
            .names
            .iter()
            .map(|name| {
                self.by_name(name)
                    .ok_or_else(|| format!("folder '{key}' names '{name}', which has no prefab record"))
            })
            .collect()
    }

    /// Absorb the entries `self` does not already have, `self` winning every collision.
    ///
    /// Every rules capture is a partial dump — it holds the prefabs that *that* run happened to
    /// load, so no single one covers the library. `v3_riversource` is in the 4500 assets capture
    /// and in neither 1000 dungeon capture, which is why `locate` merges rather than picking.
    ///
    /// Collisions keep `self` so the result respects `locate`'s candidate priority. `capped` is
    /// OR-ed: one truncated source leaves an absent prefab ambiguous no matter how many others
    /// were complete.
    pub(crate) fn absorb(&mut self, other: AssetRules) {
        self.index = std::sync::OnceLock::new();
        for prefab in other.prefabs {
            if self.by_name(&prefab.name).is_none() {
                self.prefabs.push(prefab);
            }
        }
        for listing in other.folders {
            let known = self
                .folders
                .iter()
                .any(|f| f.folder == listing.folder && f.use_probabilities == listing.use_probabilities);
            if !known {
                self.folders.push(listing);
            }
        }
        self.capped |= other.capped;
    }
}

pub(crate) fn read(path: &Path) -> Result<AssetRules, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    // See `json::DUMP_NOISE` — this dump carries the same re-serialised `prefabAttribute` and
    // nothing below reads it.
    let mut root =
        json::parse_skipping(&text, json::DUMP_NOISE).map_err(|e| format!("{}: {e}", path.display()))?;

    // Moved out of the tree rather than copied out of it: the nine rule arrays this keeps per
    // prefab are most of the file, and the tree is dropped on the next line either way.
    let prefabs = root
        .take("prefabs")
        .map(Value::into_array)
        .unwrap_or_default()
        .into_iter()
        .map(prefab)
        .collect::<Result<Vec<_>, String>>()?;

    let folders = root
        .get("folders")
        .map(Value::array)
        .unwrap_or(&[])
        .iter()
        .map(|entry| FolderListing {
            folder: entry.get("folder").and_then(Value::string).unwrap_or("").to_string(),
            use_probabilities: truthy(entry.get("useProbabilities")),
            names: entry
                .get("names")
                .map(Value::array)
                .unwrap_or(&[])
                .iter()
                .filter_map(|n| n.string().map(str::to_string))
                .collect(),
        })
        .collect();

    Ok(AssetRules { prefabs, folders, capped: truthy(root.get("capped")), index: Default::default() })
}

/// Takes the entry by value so the rule arrays can be moved out of it — see [`Value::take`].
///
/// Every scalar is read *before* the first take, because a taken key is gone: `sequences_captured`
/// in particular asks whether `pathSequences` was present at all, which is a different world from
/// an empty one, and reading it after the loop would answer for the loop rather than the dump.
fn prefab(mut entry: Value) -> Result<AssetPrefab, String> {
    let name = entry.get("name").and_then(Value::string).unwrap_or("").to_string();
    let id = entry.get("id").and_then(Value::i64).unwrap_or(0) as u32;
    let local_scale = entry.get("localScale").and_then(Value::vec3).unwrap_or([1.0; 3]);
    let sequences_captured = entry.get("pathSequences").is_some();
    let local_rotation = {
        let get =
            |axis: &str| entry.path(&format!("localRotation.{axis}")).and_then(Value::f32).unwrap_or(0.0);
        [get("x"), get("y"), get("z"), get("w")]
    };

    let mut rules = BTreeMap::new();
    for key in RULE_KEYS.iter().chain(["terrainModifiers", "pathSequences"].iter()) {
        rules.insert(key.to_string(), entry.take(key).map(Value::into_array).unwrap_or_default());
    }

    Ok(AssetPrefab {
        id,
        name,
        local_rotation,
        local_scale,
        rules,
        sequences_captured,
    })
}


fn truthy(value: Option<&Value>) -> bool {
    matches!(value, Some(Value::Bool(true)))
}

mod load;
pub(crate) use load::{load_folder, locate, LoadedPrefab, SequenceRule};

/// The MonoBehaviour components `FindAll<T>` cannot reach — see [`dungeon`].
#[cfg(test)]
pub(crate) mod dungeon;

#[cfg(test)]
mod tests;
