//! JSON record -> dump type conversions for both files.

use crate::formats::json::Value;
use crate::unity::quat::{quat, Quat};
use crate::prefab::terrainmodifier;
use crate::unity::{v3, Vec3};

use super::{
    DumpedSegment, Entrance, EnvVolume, Link, LinkType, Prefab, Run, Socket, SocketType,
    Transition, Volume,
};

pub(super) fn run(entry: &Value) -> Result<Run, String> {
    let text = |key: &str| entry.get(key).and_then(Value::string).unwrap_or_default().to_string();
    Ok(Run {
        connection_type: text("connectionType"),
        entrance_folder: text("entranceFolder"),
        link_folder: text("linkFolder"),
        end_folder: text("endFolder"),
        transition_folder: text("transitionFolder"),
        entrances: entry
            .get("entrances")
            .map(Value::array)
            .unwrap_or_default()
            .iter()
            .map(entrance)
            .collect::<Result<_, _>>()?,
        segments: entry
            .get("segments")
            .map(Value::array)
            .unwrap_or_default()
            .iter()
            .map(segment)
            .collect(),
    })
}

fn entrance(entry: &Value) -> Result<Entrance, String> {
    let name = entry.get("name").and_then(Value::string).unwrap_or_default().to_string();
    Ok(Entrance {
        position: vec3(entry.get("position")).ok_or("entrance without a position")?,
        rotation: quaternion(entry.get("rotation")).ok_or("entrance without a rotation")?,
        connect_types: entry
            .get("pathConnects")
            .map(Value::array)
            .unwrap_or_default()
            .iter()
            .map(|c| c.get("type").and_then(Value::string).unwrap_or_default().to_string())
            .collect(),
        link: link(entry.get("link"))
            .ok_or_else(|| format!("entrance {name} has no DungeonBaseLink"))?,
        name,
    })
}

fn segment(entry: &Value) -> DumpedSegment {
    let int = |key: &str| entry.get(key).and_then(Value::i64).unwrap_or(0) as i32;
    DumpedSegment {
        position: vec3(entry.get("position")).unwrap_or(v3(0.0, 0.0, 0.0)),
        rotation: quaternion(entry.get("rotation")).unwrap_or(quat(0.0, 0.0, 0.0, 1.0)),
        prefab_id: entry.get("prefabId").and_then(Value::i64).map(|id| id as u32),
        link_id: entry.get("linkId").and_then(Value::i64),
        score: int("score"),
        cost: int("cost"),
        floor: int("floor"),
    }
}

pub(super) fn prefab(entry: &Value) -> Result<Prefab, String> {
    let rules = |key: &str| entry.get(key).map(Value::array).unwrap_or_default();
    // The gates PlaceMonuments transcribed and this stage does not run at all. A dungeon prefab
    // carrying one would mean the stage has a filter the port silently ignores.
    //
    // `terrainPlacements` is in the list for a different reason: this stage runs only the modifier
    // half of `World.SpawnPrefab`, and no `underwater-lab-*` prefab carries a placement — a fact
    // about asset data, not code. A build that adds one here must stop rather than quietly
    // under-write.
    let unported = [
        "terrainFilters",
        "terrainChecks",
        "waterChecks",
        "environmentVolumeChecks",
        "terrainPlacements",
    ]
    .iter()
    .any(|key| !rules(key).is_empty());

    Ok(Prefab {
        id: entry.get("id").and_then(Value::i64).ok_or("dungeon prefab without id")? as u32,
        name: entry.get("name").and_then(Value::string).unwrap_or_default().to_string(),
        loaded_from: entry.get("loadedFrom").and_then(Value::string).unwrap_or_default().to_string(),
        load_index: entry.get("loadIndex").and_then(Value::i64).unwrap_or(0) as usize,
        count: entry.get("count").and_then(Value::i64).unwrap_or(1).max(1) as usize,
        link: link(entry.get("link")),
        transition: transition(entry.get("transition")),
        env_volumes: entry
            .get("environmentVolumes")
            .map(Value::array)
            .unwrap_or_default()
            .iter()
            .filter_map(env_volume)
            .collect(),
        modifiers: terrainmodifier::read(rules("terrainModifiers"))?,
        has_unported_rules: unported,
    })
}

fn link(entry: Option<&Value>) -> Option<Link> {
    let entry = entry.filter(|v| !matches!(v, Value::Null))?;
    let int = |key: &str, fallback: i64| entry.get(key).and_then(Value::i64).unwrap_or(fallback) as i32;
    let id = entry.get("id").and_then(Value::i64)?;
    Some(Link {
        id,
        kind: link_type(entry.get("type"))?,
        cost: int("cost", 1),
        max_floor: int("maxFloor", -1),
        max_count_local: int("maxCountLocal", -1),
        max_count_global: int("maxCountGlobal", -1),
        max_count_identifier: int("maxCountIdentifier", -1),
        sockets: entry
            .get("sockets")
            .map(Value::array)
            .unwrap_or_default()
            .iter()
            .enumerate()
            .filter_map(|(index, s)| socket(id, index, s))
            .collect(),
        volumes: entry
            .get("volumes")
            .map(Value::array)
            .unwrap_or_default()
            .iter()
            .filter_map(volume)
            .collect(),
    })
}

fn socket(link_id: i64, index: usize, entry: &Value) -> Option<Socket> {
    Some(Socket {
        id: (link_id, index),
        kind: socket_type(entry.get("type"))?,
        male: matches!(entry.get("male"), Some(Value::Bool(true))),
        female: matches!(entry.get("female"), Some(Value::Bool(true))),
        local_position: vec3(entry.get("localPosition"))?,
        local_rotation: quaternion(entry.get("localRotation"))?,
        forward: vec3(entry.get("forward"))?,
    })
}

fn volume(entry: &Value) -> Option<Volume> {
    Some(Volume {
        center: vec3(entry.get("center"))?,
        size: vec3(entry.get("size"))?,
        local_position: vec3(entry.get("localPosition"))?,
        local_rotation: quaternion(entry.get("localRotation"))?,
    })
}

/// The `environmentVolumes` array of any prefab record. Shared with `dungeon_grid`, whose
/// `IsValidPrefabPlacement` reads the same components through a different check.
pub(crate) fn env_volumes(entry: Option<&Value>) -> Vec<EnvVolume> {
    entry.map(Value::array).unwrap_or_default().iter().filter_map(env_volume).collect()
}

fn env_volume(entry: &Value) -> Option<EnvVolume> {
    Some(EnvVolume {
        kind: environment_type(entry.get("type").and_then(Value::string)?)?,
        center: vec3(entry.get("center"))?,
        size: vec3(entry.get("size"))?,
        position: vec3(entry.get("position"))?,
        rotation: quaternion(entry.get("rotation"))?,
        lossy_scale: vec3(entry.get("lossyScale"))?,
    })
}

fn transition(entry: Option<&Value>) -> Option<Transition> {
    let entry = entry.filter(|v| !matches!(v, Value::Null))?;
    Some(Transition {
        kind: socket_type(entry.get("type"))?,
        neighbour1: link_type(entry.get("neighbour1"))?,
        neighbour2: link_type(entry.get("neighbour2"))?,
    })
}

/// `EnvironmentType`, a `[Flags]` enum that `ToString()` renders as a comma-separated name list
/// (and as `"0"` when no bit is set). Parsed rather than pattern-matched on the whole string, since
/// a volume routinely carries two or three bits.
pub(crate) const UNDERWATER_LAB: i32 = 0x40;

fn environment_type(text: &str) -> Option<i32> {
    let mut bits = 0;
    for name in text.split(',') {
        bits |= match name.trim() {
            "0" | "" => 0,
            "Underground" => 1,
            "Building" => 2,
            "Outdoor" => 4,
            "Elevator" => 8,
            "PlayerConstruction" => 0x10,
            "TrainTunnels" => 0x20,
            "UnderwaterLab" => UNDERWATER_LAB,
            "Submarine" => 0x80,
            "BuildingDark" => 0x100,
            "BuildingVeryDark" => 0x200,
            "NoSunlight" => 0x400,
            "SpatiallyAware" => 0x800,
            "Entrance" => 0x1000,
            _ => return None,
        };
    }
    Some(bits)
}

fn socket_type(entry: Option<&Value>) -> Option<SocketType> {
    match entry.and_then(Value::string)? {
        "Horizontal" => Some(SocketType::Horizontal),
        "Vertical" => Some(SocketType::Vertical),
        "Pillar" => Some(SocketType::Pillar),
        _ => None,
    }
}

fn link_type(entry: Option<&Value>) -> Option<LinkType> {
    match entry.and_then(Value::string)? {
        "Room" => Some(LinkType::Room),
        "Corridor" => Some(LinkType::Corridor),
        "End" => Some(LinkType::End),
        _ => None,
    }
}

fn vec3(entry: Option<&Value>) -> Option<Vec3> {
    entry.and_then(Value::vec3).map(|c| v3(c[0], c[1], c[2]))
}

fn quaternion(entry: Option<&Value>) -> Option<Quat> {
    let entry = entry?;
    let f = |key: &str| entry.get(key).and_then(Value::f32);
    Some(quat(f("x")?, f("y")?, f("z")?, f("w")?))
}
