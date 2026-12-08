//! Reading `monuments.json` — the er-prefab placement metadata `PlaceMonuments` scores against.
//!
//! Captured by `probe/MonumentDump.cs` rather than read from the asset bundles; see docs/spec/PORT-SPEC.md
//! section 4 for why. The rule arrays are kept as raw JSON until each gate is actually ported, so
//! that adding a gate is a change in one place rather than a schema migration here.

use std::collections::BTreeMap;
use std::path::Path;

use crate::formats::json::{self, Value};

pub struct MonumentPrefab {
    pub id: u32,
    /// How many elements of this id the folder's `Prefab.Load` returned. Records are deduped by id
    /// but the array is not: `unique_environment/jungle` loads `ue_jungle_swamp_a` three times, and
    /// each copy gets its own slot in the shuffled array and its own attempt loop. `None` on a
    /// trace captured before the count was dumped, where it has to be solved from the RNG stream.
    pub count: Option<usize>,
    pub name: String,
    pub folder: String,
    /// The `assets/bundled/prefabs/autospawn/<ResourceFolder>/` path the dump loaded this from —
    /// the only field that keys a prefab back to the stage that loads it. `folder` is
    /// `Prefab.Folder`, which is backslash-separated and has no trailing slash, so it does not.
    /// Empty on a trace captured before the field existed.
    pub(crate) loaded_from: String,
    /// `PrefabPriority + 1`, or `PrefabPriority.Low` when the prefab has no parameters — the same
    /// fallback `Process` applies before raising it to the fourth power for the base score.
    pub(crate) priority: i32,
    /// The load order's sort key, which is **not** `priority`: `Prefab.PriorityCompare` falls back
    /// to `PrefabPriority.Default` where the score falls back to `Low`, and does not add the 1.
    /// See [`crate::prefab::order::Rank`].
    pub rank: crate::prefab::order::Rank,
    /// Whether `rank` came from the dump or was reconstructed from `priority`. False on any trace
    /// captured before `priorityRaw` was added.
    pub rank_captured: bool,
    pub(crate) min_world_size: i32,
    /// `MonumentInfo.Bounds`, the box `GetDistanceInfo` builds its OBB from. Zero on some
    /// prefabs, which is genuine serialised data rather than a capture failure.
    pub(crate) bounds_center: [f32; 3],
    pub(crate) bounds_size: [f32; 3],
    pub(crate) local_rotation: [f32; 4],
    pub local_scale: [f32; 3],
    /// `DecorSocketMale`/`DecorSocketFemale` world positions. Only `PlaceCliffs` reads them, to
    /// chain a cliff's male socket onto the next cliff's female one. `None` means the prefab has no
    /// such socket, which is how that stage partitions its three candidate arrays.
    pub(crate) decor_socket_male: Option<[f32; 3]>,
    pub(crate) decor_socket_female: Option<[f32; 3]>,
    /// Whether the prefab overrides `PlaceCliffs`'s slope, height and scale limits. No prefab in
    /// `decor/cliff_coastal` does, so the port errors rather than guessing at the override.
    pub(crate) has_place_cliff_parameters: bool,
    /// `MonumentInfo.DungeonEntrance`, resolved to scalars by the probe — `FieldWalker` stubs any
    /// `UnityEngine.Object` to a `$ref`, so a trace captured before that resolution reads `None`
    /// here even for a prefab that has one. `dungeon_entrance_captured` tells the two apart.
    pub(crate) dungeon_entrance: Option<crate::prefab::dungeon::DungeonEntrance>,
    /// Whether the prefab has one at all, which the `$ref` stub does record.
    pub(crate) has_dungeon_entrance: bool,
    /// `MonumentInfo.Tier`, a `MonumentTier` mask. `-1` is the usual value; a dumped `0` masks to
    /// nothing and makes `CheckPlacement` unconditionally false.
    pub(crate) tier: i32,
    /// `MonumentInfo.HasDungeonLink`. `None` on a record that does not carry the field at all, which
    /// is a different thing from `false`: the flag decides which of
    /// `PlaceMonumentsRoadside.GetDistanceInfo`'s two partitions a monument lands in, so reading an
    /// absent one as `false` would be a wrong answer rather than a missing one — see
    /// [`crate::stages::monuments_roadside`], which errors on `None`.
    pub(crate) has_dungeon_link: Option<bool>,
    /// `MinWaterLevel()` of a `WaterBody` child whose `Type` is `Lake`, evaluated in-game because
    /// it reads `Collider.bounds`. `None` for every prefab without one, where the branch is a
    /// constant pass.
    pub(crate) lake_min_water_level: Option<f32>,
    /// Keyed by the dump's field name — `terrainFilters`, `waterChecks`, and so on.
    pub rules: BTreeMap<String, Vec<Value>>,
    /// Whether the capture actually walked the attribute library for this prefab. `MonumentDump`
    /// scopes that to one folder and writes `null` for the rest, which reads the same as "this
    /// prefab genuinely has no rules" once parsed — and a port that silently skips a gate looks
    /// like a port that gets it wrong.
    pub rules_captured: bool,
}

/// The `PrefabAttribute` arrays. These are what `MonumentDump` walks the attribute library for, and
/// what it writes `null` for outside the folder it was scoped to — so these, and only these, say
/// whether a prefab's rules were captured.
const ATTRIBUTE_KEYS: [&str; 8] = [
    "terrainFilters",
    "terrainAnchors",
    "terrainChecks",
    "terrainModifiers",
    "terrainPlacements",
    "waterChecks",
    "decorComponents",
    "environmentVolumeChecks",
];

/// Walked off the prefab's **transform**, not the attribute library, so they are present in every
/// dump regardless of scoping. `CheckEnvironmentVolumes` is the only gate that reads
/// `environmentVolumes` and the only one that reads no attribute array, so leaving it out of `rules`
/// would hide the gate entirely.
///
/// **They must stay out of [`MonumentPrefab::rules_captured`].** Counting them there makes the flag
/// read `true` on a dump with every attribute array `null`, and the caller then runs the whole
/// selection with no decor components and no terrain anchors, which misplaces every monument and
/// reports nothing.
const TRANSFORM_KEYS: [&str; 2] = ["pathConnects", "environmentVolumes"];

/// Every key [`MonumentPrefab::rules`] is keyed by. For reading and reporting only — asking whether
/// a capture *happened* is [`ATTRIBUTE_KEYS`]' job and nothing else's.
fn rule_keys() -> impl Iterator<Item = &'static str> {
    ATTRIBUTE_KEYS.into_iter().chain(TRANSFORM_KEYS)
}

/// [`json::deflated_file`], not `read_to_string`: `monuments.json` is ~1 GB, nearly all of it the
/// `prefabAttribute` copy under every nested component, and reading it whole dominates peak memory.
/// Deflating rewrites the dead key once on the way in, streaming a record at a time, and the result
/// is memoised on the path. Same records: `read_text` skips the key either way, so no caller can tell.
pub fn read(path: &Path) -> Result<Vec<MonumentPrefab>, String> {
    let text = json::deflated_file(path, json::DUMP_NOISE)?;
    read_text(&text).map_err(|e| format!("{}: {e}", path.display()))
}

/// The same records from text already in hand. [`crate::stagekit::placer::slice`] cuts the few records a
/// decor folder needs out of a 265 MB `decor.json` by byte scan and parses only those, so it holds
/// the document but no file.
///
/// [`json::DUMP_NOISE`]: these records carry the same re-serialised `prefabAttribute` under every
/// nested component as `monuments.json` does, and nothing here reads it.
pub(crate) fn read_text(text: &str) -> Result<Vec<MonumentPrefab>, String> {
    json::parse_skipping(text, json::DUMP_NOISE)?.array().iter().map(one).collect()
}

/// One record. Public because the rules dump is ~1 GB and cannot be read whole:
/// [`crate::stagekit::monument::rules`] pulls single objects out of it by folder or name, and they have to
/// parse through the same code as a whole-file read rather than a second field list.
/// Also notes the id's name in [`crate::prefab::names`].
pub(crate) fn one(entry: &Value) -> Result<MonumentPrefab, String> {
    if let (Some(id), Some(name)) = (entry.get("id").and_then(Value::i64), entry.get("name").and_then(Value::string)) {
        crate::prefab::names::note(id as u32, name);
    }
    {
        {
            let vec3 = |dotted: &str| entry.path(dotted).and_then(Value::vec3).unwrap_or([0.0; 3]);
            Ok(MonumentPrefab {
                // A scene-swept record has no prefab id: `SceneMonuments()` finds it on
                // `TerrainMeta.Path.Monuments`, not through a folder's `GameObjectRef`, so there is
                // nothing to take an id from. Those records exist for their `pathConnects`, and the
                // id-keyed flows — the monuments CLI's dedup and placement lookup — only ever see
                // folder records. Still an error for a folder record, where a missing id is a
                // broken dump rather than a different kind of record.
                id: match entry.get("id").and_then(Value::i64) {
                    Some(id) => id as u32,
                    None if entry.get("source").and_then(Value::string) == Some("scene") => 0,
                    None => return Err("prefab without id".to_string()),
                },
                count: entry.get("count").and_then(Value::i64).map(|n| n.max(1) as usize),
                name: entry.get("name").and_then(Value::string).unwrap_or_default().to_string(),
                folder: entry.get("folder").and_then(Value::string).unwrap_or_default().to_string(),
                loaded_from: entry
                    .get("loadedFrom")
                    .and_then(Value::string)
                    .unwrap_or_default()
                    .to_string(),
                priority: entry.get("priority").and_then(Value::i64).unwrap_or(0) as i32,
                rank: rank(entry),
                rank_captured: entry.get("priorityRaw").and_then(Value::i64).is_some(),
                min_world_size: entry
                    .path("monumentInfo.MinWorldSize")
                    .and_then(Value::i64)
                    .unwrap_or(0) as i32,
                bounds_center: vec3("monumentInfo.Bounds.center"),
                bounds_size: vec3("monumentInfo.Bounds.size"),
                local_rotation: quaternion(entry.get("localRotation")),
                local_scale: entry.get("localScale").and_then(Value::vec3).unwrap_or([1.0; 3]),
                decor_socket_male: entry
                    .path("decorSocketMale.worldPosition")
                    .and_then(Value::vec3),
                decor_socket_female: entry
                    .path("decorSocketFemale.worldPosition")
                    .and_then(Value::vec3),
                has_place_cliff_parameters: entry
                    .get("placeCliffParameters")
                    .is_some_and(|v| !matches!(v, Value::Null)),
                dungeon_entrance: entry.get("dungeonEntrance").and_then(|e| {
                    let f = |key: &str| e.get(key).and_then(Value::f32);
                    Some(crate::prefab::dungeon::DungeonEntrance {
                        position: e.get("position").and_then(Value::vec3).map(|c| {
                            crate::unity::v3(c[0], c[1], c[2])
                        })?,
                        min_distance: f("minDistance")?,
                        link_height: f("linkHeight")?,
                        link_radius: f("linkRadius")?,
                        cell_size: e.get("cellSize").and_then(Value::i64)? as i32,
                    })
                }),
                has_dungeon_entrance: !matches!(
                    entry.path("monumentInfo.DungeonEntrance"),
                    None | Some(Value::Null)
                ),
                tier: tier(entry.path("monumentInfo.Tier")),
                has_dungeon_link: match entry.path("monumentInfo.HasDungeonLink") {
                    Some(Value::Bool(flag)) => Some(*flag),
                    _ => None,
                },
                lake_min_water_level: entry
                    .path("waterBody")
                    .filter(|water| water.get("type").and_then(Value::string) == Some("Lake"))
                    .and_then(|water| water.get("minWaterLevel"))
                    .and_then(Value::f32),
                rules_captured: ATTRIBUTE_KEYS
                    .iter()
                    .any(|key| matches!(entry.get(key), Some(Value::Array(_)))),
                rules: rule_keys()
                    .map(|key| (key.to_string(), entry.get(key).map(|v| v.array().to_vec()).unwrap_or_default()))
                    .collect(),
            })
        }
    }
}

/// `priorityRaw` and `spawnedCount` were added to the dump after the first monument captures, so an
/// older trace has neither. Falling back to `priority - 1` is right whenever `Parameters` exists and
/// wrong by exactly the `Low`/`Default` asymmetry when it does not — which only matters for a folder
/// whose prefabs disagree, so the fallback is reported rather than applied silently.
fn rank(entry: &Value) -> crate::prefab::order::Rank {
    let priority = match entry.get("priorityRaw").and_then(Value::i64) {
        Some(raw) => raw as i32,
        None => entry.get("priority").and_then(Value::i64).unwrap_or(1) as i32 - 1,
    };
    crate::prefab::order::Rank {
        priority,
        spawned_count: entry.get("spawnedCount").and_then(Value::i64).unwrap_or(0) as i32,
    }
}

/// `MonumentTier`. The probe writes masks as strings — `"-1"` for the all-tiers default, or the
/// flag names when the mask is a real combination.
fn tier(value: Option<&Value>) -> i32 {
    const TIERS: [(&str, i32); 3] = [("Tier0", 1), ("Tier1", 2), ("Tier2", 4)];
    match value {
        None | Some(Value::Null) => -1,
        Some(value) => match value.i64() {
            Some(number) => number as i32,
            None => match value.string() {
                Some(text) => text.trim().parse().unwrap_or_else(|_| {
                    crate::terrain::flags::parse(text, &TIERS).unwrap_or(-1)
                }),
                None => -1,
            },
        },
    }
}

fn quaternion(value: Option<&Value>) -> [f32; 4] {
    let identity = [0.0, 0.0, 0.0, 1.0];
    let Some(value) = value else { return identity };
    if let Value::Array(items) = value {
        if items.len() >= 4 {
            let at = |i: usize| items[i].f32().unwrap_or(0.0);
            return [at(0), at(1), at(2), at(3)];
        }
        return identity;
    }
    let at = |key: &str| value.get(key).and_then(Value::f32);
    match (at("x"), at("y"), at("z"), at("w")) {
        (Some(x), Some(y), Some(z), Some(w)) => [x, y, z, w],
        _ => identity,
    }
}

#[cfg(test)]
mod tests;
