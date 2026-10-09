//! The `dungeonrules.json` records `probe/DungeonDump.cs` writes for the **grid** stage's five
//! folders. The run file is [`super::runfile`].
//!
//! `gridLinkChild` and `gridVolume` are absent from older dumps. Without them phase 2 cannot run at
//! all, and every later phase is downstream of it.
//!
//! `gridLink` (the `Prefab<T>.Component` cast) and `gridLinkChild` (`GetComponentInChildren`) are
//! **different fields and both are needed**: the `tunnel-link` prefabs answer to the first, the
//! `tunnel-station` prefabs only to the second, and the station distance metric reads the station's.
//! A dump where `gridLinkChild` and `gridLink` agree was taken with
//! `GetComponentInChildren<T>()` rather than `GetComponentInChildren<T>(true)`, which skips inactive
//! children and reads identically to "this prefab has none".

use std::path::Path;

use crate::prefab::terrain_checks::{TerrainCheck, TerrainFilter};
use crate::formats::json::{self, Value};
use crate::unity::quat::{quat, Quat};
use crate::stagekit::dungeon::base_dump::EnvVolume;
use crate::prefab::terrainmodifier::{self, Modifier};
use crate::prefab::terrainplacement::TerrainPlacement;
use crate::unity::{v3, Vec3};

/// `DungeonGridConnectionType`. `None` is 0 and the C# tests it as an integer in places
/// (`dungeonGridConnectionHash3.West ? (int)prefab7.Component.West : ..`), so the discriminant is
/// part of the contract.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Connection {
    None = 0,
    TrainTunnel = 1,
}

/// `DungeonGridConnectionVariant`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Variant {
    A,
    B,
}

/// `DungeonGridLinkType`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LinkType {
    Default,
    Elevator,
    Transition,
}

/// One end of a `DungeonGridLink`. The stage reads exactly `localPosition` and `localRotation` off
/// the socket transform and nothing else.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Socket {
    pub(crate) local_position: Vec3,
    pub(crate) local_rotation: Quat,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct GridLink {
    pub(crate) up_type: LinkType,
    pub(crate) down_type: LinkType,
    pub(crate) priority: i32,
    pub(crate) rotation: i32,
    pub(crate) up: Socket,
    pub(crate) down: Socket,
}

/// `DungeonVolume` — `bounds.center`, `bounds.size`, and the component transform's local pose, which
/// is all `GetBounds` reads.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Volume {
    pub(crate) center: Vec3,
    pub(crate) size: Vec3,
    pub(crate) local_position: Vec3,
    pub(crate) local_rotation: Quat,
}

#[derive(Clone, Debug)]
pub(crate) struct Cell {
    pub(crate) north: Connection,
    pub(crate) south: Connection,
    pub(crate) east: Connection,
    pub(crate) west: Connection,
    pub(crate) north_variant: Variant,
    pub(crate) south_variant: Variant,
    pub(crate) east_variant: Variant,
    pub(crate) west_variant: Variant,
    pub(crate) replaceable: bool,
    /// `AvoidNeighbours[i].resourceID`, which `ShouldAvoid` compares against a neighbour's prefab id.
    pub(crate) avoid: Vec<u32>,
}

impl Cell {
    pub(crate) fn should_avoid(&self, id: u32) -> bool {
        self.avoid.contains(&id)
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Prefab {
    pub(crate) id: u32,
    pub(crate) name: String,
    pub(crate) loaded_from: String,
    pub(crate) load_index: usize,
    /// `PrefabParameters.Count`. `Shuffle` draws `2 * array.Length`, so this is expanded rather
    /// than assumed to be 1. See [`folder`].
    pub(crate) count: usize,
    pub(crate) cell: Option<Cell>,
    /// `Prefab<DungeonGridLink>.Component` — the link folder only.
    pub(crate) link: Option<GridLink>,
    /// `Object.GetComponentInChildren<DungeonGridLink>()` — the station folder needs this one.
    pub(crate) link_child: Option<GridLink>,
    /// `Object.GetComponentInChildren<DungeonVolume>()`.
    pub(crate) volume: Option<Volume>,
    pub(crate) env_volumes: Vec<EnvVolume>,
    /// Applied by `World.AddPrefab`; **half** of why the stage leaves a map delta. `SpawnPrefab`
    /// runs `ApplyTerrainPlacements` first and `ApplyTerrainModifiers` second, and only the
    /// `tunnel-upwards` folder carries a placement.
    pub(crate) modifiers: Vec<Modifier>,
    /// `ApplyTerrainPlacements`, run *before* [`Self::modifiers`]. Order is observable: a
    /// placement's `AutoCliffTopology` pass reads the topology a modifier writes.
    pub(crate) placements: Vec<TerrainPlacement>,
    /// `ApplyTerrainChecks` / `ApplyTerrainFilters`, read **only** by the rail-replacement filter.
    pub(crate) terrain_checks: Vec<TerrainCheck>,
    pub(crate) terrain_filters: Vec<TerrainFilter>,
    /// `GetComponentInChildren<MonumentInfo>()?.transform.position`, the same filter's offset.
    pub(crate) monument_info: MonumentInfo,
}

/// Whether the dump can answer the `MonumentInfo` question at all.
///
/// [`Uncaptured`](MonumentInfo::Uncaptured) is not [`Absent`](MonumentInfo::Absent), for the reason
/// `path::dump::Procgen` keeps the same distinction: a prefab that genuinely has no `MonumentInfo`
/// adds a zero offset, and one whose offset was never recorded would silently add zero too — which
/// is a wrong answer wearing a right one's clothes. A dump predating the key is `Uncaptured`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum MonumentInfo {
    Uncaptured,
    Absent,
    At(Vec3),
}


pub(crate) fn read_rules(path: &Path) -> Result<Vec<Prefab>, String> {
    // Almost all of the file is a `prefabAttribute` under every terrain modifier — see
    // [`json::DUMP_NOISE`]. Deflated once and shared, because `dungeon_base` reads the same file at
    // its own order.
    let text = json::deflated_file(path, json::DUMP_NOISE)?;
    json::parse_skipping(&text, json::DUMP_NOISE)?
        .array()
        .iter()
        .filter(|e| {
            e.get("loadedFrom").and_then(Value::string).is_some_and(|f| f.contains("/tunnel"))
        })
        .map(prefab)
        .collect()
}

/// Indices into `prefabs` of one folder's `Prefab.Load` array, in load order, each repeated by its
/// multiplicity — the same contract as `base_dump::folder`, and for the same reason.
pub(crate) fn folder(prefabs: &[Prefab], name: &str) -> Result<Vec<usize>, String> {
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


fn prefab(entry: &Value) -> Result<Prefab, String> {
    let rules = |key: &str| entry.get(key).map(Value::array).unwrap_or_default();
    Ok(Prefab {
        id: entry.get("id").and_then(Value::i64).ok_or("grid prefab without id")? as u32,
        name: entry.get("name").and_then(Value::string).unwrap_or_default().to_string(),
        loaded_from: entry.get("loadedFrom").and_then(Value::string).unwrap_or_default().to_string(),
        load_index: entry.get("loadIndex").and_then(Value::i64).unwrap_or(0) as usize,
        count: entry.get("count").and_then(Value::i64).unwrap_or(1).max(1) as usize,
        cell: cell(entry.get("gridCell")),
        link: grid_link(entry.get("gridLink")),
        link_child: grid_link(entry.get("gridLinkChild")),
        volume: volume(entry.get("gridVolume")),
        env_volumes: crate::stagekit::dungeon::base_dump::env_volumes(entry.get("environmentVolumes")),
        modifiers: terrainmodifier::read(rules("terrainModifiers"))?,
        placements: crate::prefab::terrainplacement::read(rules("terrainPlacements"))?,
        terrain_checks: crate::prefab::terrain_checks::read_checks(rules("terrainChecks")),
        terrain_filters: crate::prefab::terrain_checks::read_filters(rules("terrainFilters"))?,
        monument_info: monument_info(entry),
    })
}

/// The key is written for every prefab, `null` included, so its absence dates the dump rather than
/// describing the prefab.
fn monument_info(entry: &Value) -> MonumentInfo {
    match entry.get("monumentInfo") {
        None => MonumentInfo::Uncaptured,
        Some(Value::Null) => MonumentInfo::Absent,
        Some(value) => value
            .vec3()
            .map(|c| MonumentInfo::At(v3(c[0], c[1], c[2])))
            .unwrap_or(MonumentInfo::Absent),
    }
}

fn cell(entry: Option<&Value>) -> Option<Cell> {
    let entry = entry.filter(|v| !matches!(v, Value::Null))?;
    let side = |key: &str| connection(entry.get(key).and_then(Value::string)?);
    let variant = |key: &str| match entry.get(key).and_then(Value::string)? {
        "A" => Some(Variant::A),
        "B" => Some(Variant::B),
        _ => None,
    };
    Some(Cell {
        north: side("north")?,
        south: side("south")?,
        east: side("east")?,
        west: side("west")?,
        north_variant: variant("northVariant")?,
        south_variant: variant("southVariant")?,
        east_variant: variant("eastVariant")?,
        west_variant: variant("westVariant")?,
        replaceable: matches!(entry.get("replaceable"), Some(Value::Bool(true))),
        avoid: entry
            .get("avoidNeighbours")
            .map(Value::array)
            .unwrap_or_default()
            .iter()
            .filter_map(|v| v.i64().map(|id| id as u32))
            .collect(),
    })
}

fn connection(text: &str) -> Option<Connection> {
    match text {
        "None" => Some(Connection::None),
        "TrainTunnel" => Some(Connection::TrainTunnel),
        _ => None,
    }
}

fn link_type(text: &str) -> Option<LinkType> {
    match text {
        "Default" => Some(LinkType::Default),
        "Elevator" => Some(LinkType::Elevator),
        "Transition" => Some(LinkType::Transition),
        _ => None,
    }
}

pub(super) fn grid_link(entry: Option<&Value>) -> Option<GridLink> {
    let entry = entry.filter(|v| !matches!(v, Value::Null))?;
    let int = |key: &str| entry.get(key).and_then(Value::i64).unwrap_or(0) as i32;
    Some(GridLink {
        up_type: link_type(entry.get("upType").and_then(Value::string)?)?,
        down_type: link_type(entry.get("downType").and_then(Value::string)?)?,
        priority: int("priority"),
        rotation: int("rotation"),
        up: Socket {
            local_position: vec3(entry.get("upSocketPosition"))?,
            local_rotation: quaternion(entry.get("upSocketRotation"))?,
        },
        down: Socket {
            local_position: vec3(entry.get("downSocketPosition"))?,
            local_rotation: quaternion(entry.get("downSocketRotation"))?,
        },
    })
}

pub(super) fn volume(entry: Option<&Value>) -> Option<Volume> {
    let entry = entry.filter(|v| !matches!(v, Value::Null))?;
    Some(Volume {
        center: vec3(entry.get("center"))?,
        size: vec3(entry.get("size"))?,
        local_position: vec3(entry.get("localPosition"))?,
        local_rotation: quaternion(entry.get("localRotation"))?,
    })
}

pub(super) fn vec3(entry: Option<&Value>) -> Option<Vec3> {
    entry.and_then(Value::vec3).map(|c| v3(c[0], c[1], c[2]))
}

pub(super) fn quaternion(entry: Option<&Value>) -> Option<Quat> {
    let entry = entry?;
    let f = |key: &str| entry.get(key).and_then(Value::f32);
    Some(quat(f("x")?, f("y")?, f("z")?, f("w")?))
}
