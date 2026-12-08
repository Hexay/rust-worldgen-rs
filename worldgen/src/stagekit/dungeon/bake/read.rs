//! Parsing the two bakes into a [`Library`].

use std::collections::HashMap;
use std::path::Path;

use super::{Anchor, BakedBlocker, ChildMonument, Connect, Library, Parts};
use crate::formats::bake::fields;
use crate::formats::json::{self, Value};
use crate::unity::matrix::Matrix4x4;
use crate::stagekit::dungeon::grid_dump::{GridLink, LinkType, Socket, Volume};

/// The bake's 16 floats as a [`Matrix4x4`].
///
/// The artefact is column-major — Unity's own flat layout — and `Matrix4x4` here is row-major, so
/// this transposes exactly as `envvolume::bake::template` does. Reading it straight through would put
/// the translation in the last row and every composed position would be wrong by the rotation.
pub(crate) fn matrix(v: Option<&Value>) -> Result<Matrix4x4, String> {
    let a = v.map(Value::array).unwrap_or_default();
    if a.len() != 16 {
        return Err(format!("a local matrix has {} floats, not 16", a.len()));
    }
    let at = |i: usize| a[i].f32().unwrap_or(0.0);
    let mut m = [[0.0f32; 4]; 4];
    for c in 0..4 {
        for r in 0..4 {
            m[r][c] = at(c * 4 + r);
        }
    }
    Ok(Matrix4x4 { m })
}

fn present(v: &&Value) -> bool {
    !matches!(v, Value::Null)
}

fn link_type(value: i64) -> LinkType {
    match value {
        1 => LinkType::Elevator,
        2 => LinkType::Transition,
        _ => LinkType::Default,
    }
}

/// A socket is nullable in the bake and **not** optional in [`GridLink`], so a missing one is
/// refused rather than defaulted. A zero pose is a plausible value that would place a link end at
/// the entrance's own origin.
fn socket(entry: Option<&Value>, which: &str, prefab: &str) -> Result<Socket, String> {
    let v = entry.filter(present).ok_or_else(|| {
        format!("{prefab}'s DungeonGridLink has no {which} socket, so the link cannot be built")
    })?;
    Ok(Socket {
        local_position: fields::vec3(v.get("position")),
        local_rotation: fields::rotation(v.get("rotation")),
    })
}

impl Library {
    /// Both files together: an entrance needs `volume`, `link` and `path_connects`, and a library
    /// missing either half cannot produce one.
    pub(crate) fn read(parts_path: &Path, connects_path: &Path) -> Result<Library, String> {
        let mut parts = HashMap::new();
        let text = std::fs::read_to_string(parts_path)
            .map_err(|e| format!("{}: {e}", parts_path.display()))?;
        let root = json::parse(&text).map_err(|e| format!("{}: {e}", parts_path.display()))?;
        for prefab in root.get("prefabs").map(Value::array).unwrap_or_default() {
            let name = prefab.get("name").and_then(Value::string).unwrap_or_default().to_string();
            let volume = prefab.get("dungeonVolume").filter(present).map(|v| Volume {
                center: fields::vec3(v.get("center")),
                size: fields::vec3(v.get("size")),
                local_position: fields::vec3(v.get("localPosition")),
                local_rotation: fields::rotation(v.get("localRotation")),
            });
            let link = match prefab.get("gridLink").filter(present) {
                Some(v) => {
                    let int = |k: &str| v.get(k).and_then(Value::i64).unwrap_or(0);
                    Some(GridLink {
                        up_type: link_type(int("upType")),
                        down_type: link_type(int("downType")),
                        priority: int("priority") as i32,
                        rotation: int("rotation") as i32,
                        up: socket(v.get("upSocket"), "up", &name)?,
                        down: socket(v.get("downSocket"), "down", &name)?,
                    })
                }
                None => None,
            };
            parts.insert(name, Parts { volume, link });
        }

        let mut anchors: HashMap<String, Vec<Anchor>> = HashMap::new();
        let mut connects: HashMap<String, Vec<Connect>> = HashMap::new();
        let mut monuments: HashMap<String, Vec<ChildMonument>> = HashMap::new();
        let mut blockers: HashMap<String, Vec<BakedBlocker>> = HashMap::new();
        let text = std::fs::read_to_string(connects_path)
            .map_err(|e| format!("{}: {e}", connects_path.display()))?;
        let root = json::parse(&text).map_err(|e| format!("{}: {e}", connects_path.display()))?;
        for prefab in root.get("prefabs").map(Value::array).unwrap_or_default() {
            let name = prefab.get("name").and_then(Value::string).unwrap_or_default().to_string();
            let mut here = Vec::new();
            for entry in prefab.get("entrances").map(Value::array).unwrap_or_default() {
                here.push(Anchor {
                    name: entry.get("name").and_then(Value::string).unwrap_or_default().to_string(),
                    local: matrix(entry.get("local"))?,
                    chain: crate::formats::bake::height_maps::read_chain(entry),
                });
            }
            anchors.insert(name.clone(), here);
            let mut children = Vec::new();
            for entry in prefab.get("monuments").map(Value::array).unwrap_or_default() {
                children.push(ChildMonument {
                    name: entry.get("name").and_then(Value::string).unwrap_or_default().to_string(),
                    type_value: entry.get("type").and_then(Value::i64).unwrap_or(0) as i32,
                    center: fields::vec3(entry.get("center")),
                    size: fields::vec3(entry.get("size")),
                    local: matrix(entry.get("local"))?,
                });
            }
            monuments.insert(name.clone(), children);
            let mut here_blockers = Vec::new();
            for entry in prefab.get("blockers").map(Value::array).unwrap_or_default() {
                here_blockers.push(BakedBlocker {
                    center: fields::vec3(entry.get("center")),
                    size: fields::vec3(entry.get("size")),
                    chain: crate::formats::bake::height_maps::read_chain(entry),
                });
            }
            blockers.insert(name.clone(), here_blockers);
            let mut list = Vec::new();
            for entry in prefab.get("connects").map(Value::array).unwrap_or_default() {
                list.push(Connect {
                    name: entry.get("name").and_then(Value::string).unwrap_or_default().to_string(),
                    type_value: entry.get("type").and_then(Value::i64).unwrap_or(0) as i32,
                    local: matrix(entry.get("local"))?,
                    anchor: entry.get("anchor").and_then(Value::i64).map(|a| a as usize),
                    base_anchor: entry.get("baseAnchor").and_then(Value::i64).map(|a| a as usize),
                    monument: entry.get("monument").and_then(Value::i64).map(|a| a as usize),
                    chain: crate::formats::bake::height_maps::read_chain(entry),
                });
            }
            connects.insert(name, list);
        }

        if parts.is_empty() || connects.is_empty() {
            return Err(format!(
                "{} or {} lists no prefabs",
                parts_path.display(),
                connects_path.display()
            ));
        }
        let has_blockers = root
            .get("prefabs")
            .map(Value::array)
            .unwrap_or_default()
            .iter()
            .any(|p| p.get("blockers").is_some());
        Ok(Library { parts, anchors, connects, monuments, blockers, has_blockers })
    }
}

/// Open both libraries.
pub(crate) fn open(bakes: &crate::runtime::inputs::Bakes) -> Result<Library, String> {
    let parts = bakes.dungeon_parts.as_deref().ok_or_else(|| {
        "no dungeon.json for this world and MAPX_DUNGEON_PARTS is unset — build the library with \
         tools/prefabbake --write-dungeon"
            .to_string()
    })?;
    let connects = bakes.path_connects.as_deref().ok_or_else(|| {
        "no dungeon.json for this world and MAPX_PATH_CONNECTS is unset — build the library with \
         tools/prefabbake --write-connects"
            .to_string()
    })?;
    Library::read(parts, connects)
}
