//! Turning a dumped `terrainModifiers` array into [`Modifier`]s.
//!
//! `monuments.json` and `assetrules.json` write the same `FieldWalker` shape, so one reader serves
//! the monument stages and the object placers alike. Split from the appliers because it is the half
//! that grows with the corpus rather than with the algorithm.

use super::{HeightMode, Kind, Modifier};
use crate::formats::json::Value;
use crate::unity::v3;

/// Reads a `terrainModifiers` array — `monuments.json`'s or `assetrules.json`'s, which are the same
/// `FieldWalker` shape — in library order.
///
/// An unported subclass is an error, not a skip: a stage that silently drops a modifier writes less
/// terrain than the game did and still reports whatever the diff makes of it.
pub(crate) fn read(entries: &[Value]) -> Result<Vec<Modifier>, String> {
    read_for(entries, "")
}

/// [`read`], with the prefab named in the error. The monument caller wraps its own errors with the
/// monument's name already; the object placers load a whole folder at a time and do not.
pub(crate) fn read_for(entries: &[Value], owner: &str) -> Result<Vec<Modifier>, String> {
    entries.iter().map(|entry| modifier(entry, owner)).collect()
}

fn modifier(entry: &Value, owner: &str) -> Result<Modifier, String> {
    let at = |message: String| {
        if owner.is_empty() {
            message
        } else {
            format!("{owner}: {message}")
        }
    };
    let name = entry.get("$type").and_then(Value::string).unwrap_or_default();
    let number = |key: &str, fallback: f32| entry.get(key).and_then(Value::f32).unwrap_or(fallback);
    // An `[InspectorFlags]` enum reaches JSON as a name list or a signed integer; both round-trip.
    let mask = |key: &str, table: &[(&str, i32)]| -> Result<i32, String> {
        let raw = entry.get(key).ok_or_else(|| at(format!("{name} has no {key}")))?;
        match raw.string() {
            Some(text) => crate::terrain::flags::parse(text, table),
            None => Ok(raw.i64().unwrap_or(0) as i32),
        }
    };

    let kind = match name {
        "TerrainTopologyAdd" => Kind::TopologyAdd(mask("TopologyType", &crate::terrain::flags::TOPOLOGIES)?),
        "TerrainTopologySet" => Kind::TopologySet(mask("TopologyType", &crate::terrain::flags::TOPOLOGIES)?),
        "TerrainHeightAdd" => Kind::HeightAdd(number("Delta", 1.0)),
        "TerrainHeightRaise" => Kind::HeightRaise,
        "TerrainHeightSet" => Kind::HeightSet(match entry.get("HeightMode").and_then(Value::string) {
            Some("Raise") => HeightMode::Raise,
            Some("Lower") => HeightMode::Lower,
            _ => HeightMode::Set,
        }),
        "TerrainSplatSet" => Kind::SplatSet(mask("SplatType", &SPLATS)?),
        "TerrainSplatRemove" => Kind::SplatRemove(mask("SplatType", &SPLATS)?),
        "TerrainCarve" => Kind::Carve,
        "TerrainPlacementBlocked" => Kind::PlacementBlocked,
        other => return Err(at(format!("unported TerrainModifier subclass {other:?}"))),
    };

    let world = entry.get("worldPosition").and_then(Value::vec3).unwrap_or([0.0; 3]);
    Ok(Modifier {
        kind,
        opacity: number("Opacity", 1.0),
        radius: number("Radius", 0.0),
        fade: number("Fade", 0.0),
        world_position: v3(world[0], world[1], world[2]),
    })
}

/// `TerrainSplat.Enum`. Here rather than in `flags` because only the splat modifiers read it.
pub(crate) const SPLATS: [(&str, i32); 8] = [
    ("Dirt", 1),
    ("Snow", 2),
    ("Sand", 4),
    ("Rock", 8),
    ("Grass", 16),
    ("Forest", 32),
    ("Stones", 64),
    ("Gravel", 128),
];
