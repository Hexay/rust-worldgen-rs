//! `dungeonrules.json` and `dungeon.json`, as written by `probe/DungeonDump.cs`.
//!
//! Two files with two lifetimes. The rules are asset state — sockets, volumes, costs — and do not
//! vary with seed or size, so [`crate::stagekit::placer::sibling_dump`] resolves them from any trace that has
//! them. The run file is per seed and size: the entrances as the stage found them, and
//! `segmentsTotal` as the stage left it.
//!
//! Both loaders fail loudly rather than defaulting: a dungeon stage that runs on empty inputs places nothing and
//! would then agree with any boundary whose maps it did not need to touch — a vacuous PASS, which
//! PORT-STATUS §C already counts as worthless.

use std::path::Path;

use crate::formats::json::{self, Value};
use crate::unity::quat::Quat;
use crate::prefab::terrainmodifier::Modifier;
use crate::unity::Vec3;

mod parse;

pub(crate) use parse::{env_volumes, UNDERWATER_LAB};
use parse::{prefab, run};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SocketType {
    Horizontal,
    Vertical,
    Pillar,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LinkType {
    Room,
    Corridor,
    End,
}

#[derive(Clone, Debug)]
pub(crate) struct Socket {
    /// Identity, not position: `IsOccupied` and `SocketMatches` both skip a pair whose two sockets
    /// are the **same component**, and two segments placed from one prefab share one component —
    /// so this is `(link id, index)`, matching Unity's reference compare, not a per-segment key.
    pub(crate) id: (i64, usize),
    pub(crate) kind: SocketType,
    pub(crate) male: bool,
    pub(crate) female: bool,
    pub(crate) local_position: Vec3,
    pub(crate) local_rotation: Quat,
    pub(crate) forward: Vec3,
}

#[derive(Clone, Debug)]
pub(crate) struct Volume {
    pub(crate) center: Vec3,
    pub(crate) size: Vec3,
    pub(crate) local_position: Vec3,
    pub(crate) local_rotation: Quat,
}

#[derive(Clone, Debug)]
pub(crate) struct Link {
    pub(crate) id: i64,
    pub(crate) kind: LinkType,
    pub(crate) cost: i32,
    pub(crate) max_floor: i32,
    pub(crate) max_count_local: i32,
    pub(crate) max_count_global: i32,
    pub(crate) max_count_identifier: i32,
    pub(crate) sockets: Vec<Socket>,
    pub(crate) volumes: Vec<Volume>,
}

/// One `EnvironmentVolume` component, as `CheckEnvironmentVolumesOutsideTerrain` reads it: the
/// OBB is built from the component's own transform inside the prefab, then re-transformed onto the
/// candidate pose.
#[derive(Clone, Debug)]
pub(crate) struct EnvVolume {
    pub(crate) kind: i32,
    pub(crate) center: Vec3,
    pub(crate) size: Vec3,
    pub(crate) position: Vec3,
    pub(crate) rotation: Quat,
    pub(crate) lossy_scale: Vec3,
}

#[derive(Clone, Debug)]
pub(crate) struct Prefab {
    pub(crate) id: u32,
    pub(crate) name: String,
    pub(crate) loaded_from: String,
    pub(crate) load_index: usize,
    /// `PrefabParameters.Count` — how many slots this asset occupies in the array `Prefab.Load`
    /// returned. The dump dedupes by `(folder, id)`; the array does not. See [`folder`].
    pub(crate) count: usize,
    pub(crate) link: Option<Link>,
    pub(crate) transition: Option<Transition>,
    pub(crate) env_volumes: Vec<EnvVolume>,
    /// Applied by `World.AddPrefab`, and the only reason this stage leaves a map delta at all.
    pub(crate) modifiers: Vec<Modifier>,
    /// A gate the port has not transcribed. True is a stop, not a warning — see
    /// [`crate::stagekit::placer::Prefab::has_unported_rules`].
    pub(crate) has_unported_rules: bool,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Transition {
    pub(crate) kind: SocketType,
    pub(crate) neighbour1: LinkType,
    pub(crate) neighbour2: LinkType,
}

#[derive(Clone, Debug)]
pub(crate) struct Entrance {
    pub(crate) name: String,
    pub(crate) position: Vec3,
    pub(crate) rotation: Quat,
    /// `TerrainPathConnect.Type` per child, in `GetComponentsInChildren` order. The stage uses the
    /// connects as a filter and a counter only — it never reads their transforms — so the type is
    /// the whole of what a port needs.
    pub(crate) connect_types: Vec<String>,
    pub(crate) link: Link,
}

/// One `GenerateDungeonBase` invocation as the probe saw it.
pub(crate) struct Run {
    pub(crate) connection_type: String,
    pub(crate) entrance_folder: String,
    pub(crate) link_folder: String,
    pub(crate) end_folder: String,
    pub(crate) transition_folder: String,
    pub(crate) entrances: Vec<Entrance>,
    /// `segmentsTotal`, in order. The oracle — richer than `prefabs.json`, which drops every
    /// segment whose prefab is null and keeps none of score/cost/floor.
    pub(crate) segments: Vec<DumpedSegment>,
}

pub(crate) struct DumpedSegment {
    pub(crate) position: Vec3,
    pub(crate) rotation: Quat,
    pub(crate) prefab_id: Option<u32>,
    pub(crate) link_id: Option<i64>,
    pub(crate) score: i32,
    pub(crate) cost: i32,
    pub(crate) floor: i32,
}

/// Every prefab the dump recorded, keyed by the folder it was loaded from.
pub(crate) fn read_rules(path: &Path) -> Result<Vec<Prefab>, String> {
    // Same dump, same dead weight, and normally the same file `dungeon_grid` already deflated —
    // see [`json::DUMP_NOISE`] and [`json::deflated_file`].
    let text = json::deflated_file(path, json::DUMP_NOISE)?;
    json::parse_skipping(&text, json::DUMP_NOISE)?
        .array()
        .iter()
        .map(prefab)
        .collect()
}

/// Indices into `prefabs` of one folder's `Prefab.Load` array, in load order, **each repeated by
/// its multiplicity**.
///
/// ```csharp
/// PrefabParameters component = gameObject.GetComponent<PrefabParameters>();
/// float num = (component ? component.Count : 1f);
/// for (int j = 0; (float)j < num; j++) list.Add(text);
/// ...
/// list.Sort();
/// ```
///
/// `Prefab.Load(useProbabilities: true)` puts `PrefabParameters.Count` copies of an asset in the
/// array and then sorts by name, so the copies are adjacent and `loadIndex` — the dump's index of
/// the *first* — is followed by `count - 1` more. Collapsing them is not a cosmetic loss: `Shuffle`
/// draws `2 * array.Length` randoms, so a short array desynchronises every draw after the first
/// shuffle, and the duplicated assets lose the extra weight the array gives them.
pub(crate) fn folder(prefabs: &[&Prefab], name: &str) -> Result<Vec<usize>, String> {
    let wanted = format!("assets/bundled/prefabs/autospawn/{name}/");
    let mut loaded: Vec<(usize, usize)> = prefabs
        .iter()
        .enumerate()
        .filter(|(_, p)| p.loaded_from == wanted)
        .map(|(index, p)| (p.load_index, index))
        .collect();
    if loaded.is_empty() {
        return Err(format!("dungeonrules.json: nothing loaded from {wanted}"));
    }
    loaded.sort();
    Ok(loaded.into_iter().flat_map(|(_, i)| std::iter::repeat_n(i, prefabs[i].count)).collect())
}

pub(crate) fn read_run(path: &Path) -> Result<Vec<Run>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    json::parse(&text)?
        .array()
        .iter()
        .filter(|entry| entry.get("class").and_then(Value::string) == Some("GenerateDungeonBase"))
        .map(run)
        .collect()
}
