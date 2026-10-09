//! The `dungeonComponents` block of `assetrules.json` — the socket and volume geometry
//! `GenerateDungeonGrid` and `GenerateDungeonBase` place their prefabs by.
//!
//! # Why this is a separate reader
//!
//! `DungeonGridCell`, `DungeonGridLink`, `DungeonBaseLink` and `DungeonBaseTransition` are
//! **MonoBehaviour components, not `PrefabAttribute`s**, so `FindAll<T>` cannot reach them and the
//! rest of [`crate::prefab::assetrules`] does not carry them. `probe/AssetRuleSweep.cs` walks the prefab
//! hierarchy for them instead; CAPTURE-GAPS §7 is the standing note.
//!
//! # Bits, not decimals
//!
//! Every transform here is read from its `bits` array. These are authored values and most of them
//! are exact — `4.5`, `0.7071068` — which is the reason to insist rather than a reason to relax:
//! `GenerateDungeonBase` composes a socket as `position + rotation * socket.localPosition` and the
//! result is compared byte for byte against a layer the game stamped. A decimal round trip that is
//! right for every socket but one leaves the artefact unable to distinguish a wrong input from
//! wrong arithmetic. See [`crate::formats::placementmatrix`].
//!
//! A record without a `bits` array is an error rather than a silent fall back to the decimals, for
//! the same reason it is in that module.
//!
//! # What this does not answer
//!
//! The library, not the world. Where a dungeon lands comes from
//! `TerrainMeta.Path.DungeonBaseEntrances` — the monuments an earlier stage placed — and that is a
//! per-world quantity this file knows nothing about.

use crate::formats::json::{self, raw_bits, Value};
use crate::unity::quat::Quat;
use crate::unity::Vec3;

/// A `Transform` on a socket or volume, as its local triple.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Local {
    pub(crate) name: String,
    pub(crate) position: Vec3,
    pub(crate) rotation: Quat,
    pub(crate) scale: Vec3,
}

/// `DungeonBaseSocket` — where one segment may attach to another.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct BaseSocket {
    pub(crate) transform: Local,
    /// `Horizontal` | `Vertical` | `Pillar`. Kept as the dump's string: it selects a rotation list
    /// and, for `Vertical`, adds a floor, and an unknown value must not silently become one of the
    /// three.
    pub(crate) kind: String,
    pub(crate) male: bool,
    pub(crate) female: bool,
}

/// `DungeonVolume` — the box a segment occupies, for the overlap rejection.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Volume {
    pub(crate) transform: Local,
    /// `bounds.center` and `bounds.size`, composed with the transform above by `GetBounds`. The
    /// world triple is deliberately not dumped: only the local pair is used.
    pub(crate) center: Vec3,
    pub(crate) size: Vec3,
}

/// `DungeonBaseLink` — one placeable segment.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct BaseLink {
    pub(crate) kind: String,
    pub(crate) cost: i64,
    pub(crate) max_floor: i64,
    pub(crate) max_count_local: i64,
    pub(crate) max_count_global: i64,
    pub(crate) max_count_identifier: i64,
    pub(crate) sockets: Vec<BaseSocket>,
    pub(crate) volumes: Vec<Volume>,
}

/// `DungeonGridCell` — a tunnel cell's four sides and their variants.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct GridCell {
    pub(crate) north: String,
    pub(crate) south: String,
    pub(crate) west: String,
    pub(crate) east: String,
    pub(crate) north_variant: String,
    pub(crate) south_variant: String,
    pub(crate) west_variant: String,
    pub(crate) east_variant: String,
    pub(crate) avoid_neighbours: Vec<i64>,
    pub(crate) replaceable: bool,
}

/// `DungeonGridLink` — a vertical join between two grid floors.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct GridLink {
    pub(crate) up_kind: String,
    pub(crate) down_kind: String,
    pub(crate) priority: i64,
    pub(crate) rotation: i64,
    pub(crate) up_socket: Local,
    pub(crate) down_socket: Local,
}

/// Everything the walk found on one prefab. All four lists are usually empty — only 145 of the 371
/// prefabs in a size-1000 sweep carry any.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Components {
    pub(crate) grid_cells: Vec<GridCell>,
    pub(crate) grid_links: Vec<GridLink>,
    pub(crate) base_links: Vec<BaseLink>,
    /// `DungeonBaseTransition` — carries only its three type names, no geometry of its own; it is
    /// placed at a socket the caller already computed.
    pub(crate) base_transitions: Vec<(String, String, String)>,
    /// `TerrainPathConnect` children, as `(name, InfrastructureType)`.
    ///
    /// The entrance side. `GenerateDungeonBase` iterates `Path.DungeonBaseEntrances` and skips any
    /// connect whose type is not the stage instance's `ConnectionType`, so this is what says which
    /// entrances a given instance starts from. Present on monument prefabs, which are in no dungeon
    /// folder — a capture whose walk was gated on the folder list has none of these.
    pub(crate) path_connects: Vec<(String, String)>,
}

impl Components {
    pub(crate) fn is_empty(&self) -> bool {
        self.grid_cells.is_empty()
            && self.grid_links.is_empty()
            && self.base_links.is_empty()
            && self.base_transitions.is_empty()
            && self.path_connects.is_empty()
    }
}

/// Whether the capture ran the component walk at all.
///
/// **Not the same question as "are there any components".** A sweep taken before the walk existed
/// has `dungeonComponents` on no prefab and is indistinguishable, from the records alone, from one
/// where the run loaded no dungeon folder. The probe writes this flag so a reader can tell them apart, and a caller
/// that skips the check will one day port a stage against an empty library.
pub(crate) fn walked(root: &Value) -> bool {
    matches!(root.get("dungeonWalk"), Some(Value::Bool(true)))
}

/// The components on one prefab record, or [`Components::default`] where the walk found none.
pub(crate) fn components(entry: &Value) -> Result<Components, String> {
    let Some(block) = entry.get("dungeonComponents") else {
        return Ok(Components::default());
    };
    let list = |key: &str| block.get(key).map(Value::array).unwrap_or(&[]);

    Ok(Components {
        grid_cells: list("gridCells").iter().map(grid_cell).collect::<Result<_, _>>()?,
        grid_links: list("gridLinks").iter().map(grid_link).collect::<Result<_, _>>()?,
        base_links: list("baseLinks").iter().map(base_link).collect::<Result<_, _>>()?,
        base_transitions: list("baseTransitions")
            .iter()
            .map(|t| (text(t, "type"), text(t, "neighbour1"), text(t, "neighbour2")))
            .collect(),
        path_connects: list("pathConnects")
            .iter()
            .map(|c| (text(c, "name"), text(c, "type")))
            .collect(),
    })
}

fn grid_cell(entry: &Value) -> Result<GridCell, String> {
    Ok(GridCell {
        north: text(entry, "north"),
        south: text(entry, "south"),
        west: text(entry, "west"),
        east: text(entry, "east"),
        north_variant: text(entry, "northVariant"),
        south_variant: text(entry, "southVariant"),
        west_variant: text(entry, "westVariant"),
        east_variant: text(entry, "eastVariant"),
        avoid_neighbours: entry
            .get("avoidNeighbours")
            .map(Value::array)
            .unwrap_or(&[])
            .iter()
            .filter_map(Value::i64)
            .collect(),
        replaceable: matches!(entry.get("replaceable"), Some(Value::Bool(true))),
    })
}

fn grid_link(entry: &Value) -> Result<GridLink, String> {
    Ok(GridLink {
        up_kind: text(entry, "upType"),
        down_kind: text(entry, "downType"),
        priority: number(entry, "priority"),
        rotation: number(entry, "rotation"),
        up_socket: local(entry.get("upSocket").ok_or("grid link has no upSocket")?)?,
        down_socket: local(entry.get("downSocket").ok_or("grid link has no downSocket")?)?,
    })
}

fn base_link(entry: &Value) -> Result<BaseLink, String> {
    let list = |key: &str| entry.get(key).map(Value::array).unwrap_or(&[]);
    Ok(BaseLink {
        kind: text(entry, "type"),
        cost: number(entry, "cost"),
        max_floor: number(entry, "maxFloor"),
        max_count_local: number(entry, "maxCountLocal"),
        max_count_global: number(entry, "maxCountGlobal"),
        max_count_identifier: number(entry, "maxCountIdentifier"),
        sockets: list("sockets")
            .iter()
            .map(|s| {
                Ok(BaseSocket {
                    transform: local(s)?,
                    kind: text(s, "type"),
                    male: matches!(s.get("male"), Some(Value::Bool(true))),
                    female: matches!(s.get("female"), Some(Value::Bool(true))),
                })
            })
            .collect::<Result<_, String>>()?,
        volumes: list("volumes")
            .iter()
            .map(|v| {
                Ok(Volume {
                    transform: local(v)?,
                    center: raw_bits::vec3(v, "center")?,
                    size: raw_bits::vec3(v, "size")?,
                })
            })
            .collect::<Result<_, String>>()?,
    })
}

fn local(entry: &Value) -> Result<Local, String> {
    Ok(Local {
        name: text(entry, "name"),
        position: raw_bits::vec3(entry, "localPosition")?,
        rotation: raw_bits::quaternion(entry, "localRotation")?,
        scale: raw_bits::vec3(entry, "localScale")?,
    })
}

fn text(entry: &Value, key: &str) -> String {
    entry.get(key).and_then(Value::string).unwrap_or("").to_string()
}

fn number(entry: &Value, key: &str) -> i64 {
    entry.get(key).and_then(Value::i64).unwrap_or(0)
}

/// Read a whole sweep and return every prefab that carries components, by asset name.
pub(crate) fn read(path: &std::path::Path) -> Result<(bool, Vec<(String, Components)>), String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let root = json::parse(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut out = Vec::new();
    for entry in root.get("prefabs").map(Value::array).unwrap_or(&[]) {
        let components = components(entry)?;
        if !components.is_empty() {
            out.push((
                entry.get("name").and_then(Value::string).unwrap_or("").to_string(),
                components,
            ));
        }
    }
    Ok((walked(&root), out))
}

#[cfg(test)]
mod tests;
