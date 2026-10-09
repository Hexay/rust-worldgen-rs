//! Resolving `dungeon.json` for a trace that does not carry one.
//!
//! `GenerateDungeonGrid` and `GenerateDungeonBase` both start from a list of entrances the game had
//! already placed — `TerrainMeta.Path.DungeonGridEntrances` and `.DungeonBaseEntrances`, registered
//! by `DungeonGridInfo.Awake` / `DungeonBaseInfo.Awake` on prefabs an earlier monument stage
//! spawned. Only `probe/DungeonDump.cs` records them, and not every trace ran it.
//!
//! That is enough. The entrances are a function of `(seed, salt, size, build)` and nothing
//! else, and every trace carries enough to *check* that a borrowed list is the right one:
//!
//! - **Grid entrances are already in `landmarks.json`** — `Snapshots.WriteLandmarks` dumps
//!   `DungeonGridEntrances` beside the monuments, per boundary, in every trace. Name, position and
//!   rotation can be compared directly against the borrowed record.
//! - **Base entrances are not, but they are derivable.** A `DungeonBaseInfo` is the
//!   `moonpool_1200x1500_{1,2,3}way` child of an `underwater_lab_{a,b,c}` monument, and its world
//!   transform is the monument's translated by exactly `(0, 8, 0)` with the rotation unchanged,
//!   bit-exact on every captured lab variant. `underwater_lab_d` is in the asset library but has
//!   never been placed in a captured world, so the fourth variant is asserted, not measured.
//!
//! What is borrowed after those checks pass is the part no snapshot holds: the entrance's
//! `DungeonVolume`, its `DungeonGridLink` / `DungeonBaseLink` sockets, and the stage's own folder
//! names. Those are asset state — they do not vary with seed or size — which is the same class of
//! dependency `dungeonrules.json` already is.
//!
//! The borrow itself is [`crate::formats::runstate`]; the checks below run whether the file was local or
//! borrowed, because a stale `dungeon.json` left in a trace by a re-run is the same failure with a
//! shorter path.

use std::path::{Path, PathBuf};

use crate::formats::json::{self, Value};
use crate::unity::quat::{quat, Quat};
use crate::formats::runstate;
use crate::unity::{v3, Vec3};

#[cfg(test)]
mod tests;

/// `dungeon.json` from this trace, or from another capture of the same world, carrying a record for
/// `class`.
///
/// The record is what is being looked for, not the file. Older captures hold no
/// `GenerateDungeonGrid` record — the grid half of the dump landed later than the base half — so
/// "this trace has a `dungeon.json`" and "this trace can answer for this stage" are different
/// questions, and taking the first file found asks the wrong one.
pub(crate) fn locate(trace: &Path, class: &str) -> Result<PathBuf, String> {
    let marker = format!("\"{class}\"");
    runstate::same_world_where(trace, "dungeon.json", |path| {
        runstate::answers_with(path, &marker)
    })
    .map(|dir| dir.join("dungeon.json"))
}

/// A placed object as `landmarks.json` records it — the fields both entrance checks compare.
#[derive(Clone, Debug)]
pub(crate) struct Placement {
    pub(crate) name: String,
    pub(crate) position: Vec3,
    pub(crate) rotation: Quat,
}

/// `dungeonGridEntrances` and `monuments` from one boundary's `landmarks.json`.
pub(crate) struct Boundary {
    pub(crate) monuments: Vec<Placement>,
    pub(crate) grid_entrances: Vec<Placement>,
}

pub(crate) fn boundary(input_dir: &Path) -> Result<Boundary, String> {
    let path = input_dir.join("landmarks.json");
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let root = json::parse(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    let list = |key: &str| {
        root.get(key)
            .map(Value::array)
            .unwrap_or_default()
            .iter()
            .filter_map(placement)
            .collect::<Vec<_>>()
    };
    Ok(Boundary { monuments: list("monuments"), grid_entrances: list("dungeonGridEntrances") })
}

fn placement(entry: &Value) -> Option<Placement> {
    let position = entry.get("position").and_then(Value::vec3)?;
    let rotation = entry.get("rotation")?;
    let at = |i: usize, key: &str| {
        rotation.array().get(i).and_then(Value::f32).or_else(|| rotation.get(key).and_then(Value::f32))
    };
    Some(Placement {
        name: entry.get("name").and_then(Value::string).unwrap_or_default().to_string(),
        position: v3(position[0], position[1], position[2]),
        rotation: quat(at(0, "x")?, at(1, "y")?, at(2, "z")?, at(3, "w").unwrap_or(1.0)),
    })
}

/// `DungeonBaseInfo` sits on the moonpool child of an underwater lab, `(0, 8, 0)` above the
/// monument's own origin and rotated with it. See the module docs.
pub(crate) const BASE_ENTRANCE_OFFSET: Vec3 = Vec3 { x: 0.0, y: 8.0, z: 0.0 };

/// Whether `entrance` is the `DungeonBaseInfo` of `monument`.
///
/// Exact float equality on purpose. The offset is an authored local position that the placement
/// composes onto a world transform, so the only way it is *nearly* right is if the entrance belongs
/// to a different monument — which is the case worth failing on.
pub(crate) fn is_base_entrance_of(entrance: &Placement, monument: &Placement) -> bool {
    entrance.position == monument.position + BASE_ENTRANCE_OFFSET
        && entrance.rotation == monument.rotation
}

/// Reports what a resolved `dungeon.json` agrees and disagrees with in the running trace.
///
/// Two failures, kept apart because they mean different things. A *mismatch* is a borrowed record
/// describing another world and the stage must refuse. An *uncheckable* boundary — a trace whose
/// `landmarks.json` predates the entrance dump — leaves the borrow unproven, which is a note rather
/// than a refusal: the vintage key already had to match.
pub(crate) struct Check {
    pub(crate) mismatches: Vec<String>,
    pub(crate) checked: usize,
    pub(crate) uncheckable: Option<String>,
}

impl Check {
    pub(crate) fn into_result(self, what: &str) -> Result<Option<String>, String> {
        if !self.mismatches.is_empty() {
            return Err(format!(
                "the {what} in the resolved dungeon.json are not this trace's: {}",
                self.mismatches.join("; ")
            ));
        }
        Ok(match self.uncheckable {
            Some(why) => Some(format!("{what} borrowed unchecked — {why}")),
            None => Some(format!("{} {what} agree with landmarks.json", self.checked)),
        })
    }
}

/// Compare a borrowed grid-entrance list against the boundary's own `dungeonGridEntrances`.
///
/// Order matters as much as content: the stage walks the list and the first station placed claims
/// its cell, so two entrances swapped is a different world.
pub(crate) fn check_grid(borrowed: &[Placement], input_dir: &Path) -> Result<Check, String> {
    let found = boundary(input_dir)?.grid_entrances;
    if found.is_empty() && !borrowed.is_empty() {
        return Ok(Check {
            mismatches: Vec::new(),
            checked: 0,
            uncheckable: Some(format!(
                "{} has no dungeonGridEntrances; the capture predates them",
                input_dir.join("landmarks.json").display()
            )),
        });
    }
    let mut mismatches = Vec::new();
    if found.len() != borrowed.len() {
        mismatches.push(format!("{} entrances here, {} borrowed", found.len(), borrowed.len()));
    }
    for (index, (a, b)) in found.iter().zip(borrowed).enumerate() {
        if a.name != b.name {
            mismatches.push(format!("entrance {index} is {} here, {} borrowed", a.name, b.name));
        } else if a.position != b.position || a.rotation != b.rotation {
            mismatches.push(format!("entrance {index} ({}) is at a different transform", a.name));
        }
    }
    Ok(Check { mismatches, checked: found.len(), uncheckable: None })
}

/// Match every borrowed base entrance to a distinct monument in the boundary.
///
/// The direction is one-way: it proves each borrowed entrance is a lab this trace really placed,
/// not that this trace placed no lab the borrow missed. Nothing in a snapshot says which monuments
/// carry a `DungeonBaseInfo` — `assetrules.json`'s `pathConnects` does, but only the one sweep taken
/// after the walk stopped being gated on the dungeon folders has it. [`check_source_monuments`]
/// closes that direction from the other end.
pub(crate) fn check_base(borrowed: &[Placement], input_dir: &Path) -> Result<Check, String> {
    let monuments = boundary(input_dir)?.monuments;
    let mut claimed = vec![false; monuments.len()];
    let mut mismatches = Vec::new();
    for entrance in borrowed {
        let hit = monuments
            .iter()
            .enumerate()
            .find(|(i, m)| !claimed[*i] && is_base_entrance_of(entrance, m));
        match hit {
            Some((index, _)) => claimed[index] = true,
            None => mismatches.push(format!(
                "{} at ({}, {}, {}) sits above no monument in this boundary",
                entrance.name, entrance.position.x, entrance.position.y, entrance.position.z
            )),
        }
    }
    Ok(Check { mismatches, checked: borrowed.len(), uncheckable: None })
}

/// Do the two captures agree about the monuments standing at this boundary?
///
/// [`check_base`] can only say that every entrance it was handed is real here. This says the two
/// worlds placed the same monuments in the same order, which is the direction that rules out an
/// entrance the borrow *left out* — a lab this trace placed and the other did not would have to
/// show up as a monument difference first.
///
/// Uncheckable rather than fatal when the source has no boundary of the same name: the two runs
/// resolve their `same-as.txt` chains independently, and a source that stopped at a different stage
/// says nothing either way.
pub(crate) fn check_source_monuments(input_dir: &Path, source: &Path) -> Result<Check, String> {
    let Some(dir) = input_dir.file_name().map(|name| source.join("snapshots").join(name)) else {
        return Ok(Check { mismatches: Vec::new(), checked: 0, uncheckable: Some("no boundary name".into()) });
    };
    if !dir.join("landmarks.json").is_file() {
        return Ok(Check {
            mismatches: Vec::new(),
            checked: 0,
            uncheckable: Some(format!("{} has no landmarks.json", dir.display())),
        });
    }
    let here = boundary(input_dir)?.monuments;
    let there = boundary(&dir)?.monuments;
    let mut mismatches = Vec::new();
    if here.len() != there.len() {
        mismatches.push(format!("{} monuments here, {} there", here.len(), there.len()));
    }
    for (index, (a, b)) in here.iter().zip(&there).enumerate() {
        if a.name != b.name {
            mismatches.push(format!("monument {index} is {} here, {} there", a.name, b.name));
        } else if a.position != b.position || a.rotation != b.rotation {
            mismatches.push(format!("monument {index} ({}) is at a different transform", a.name));
        }
    }
    Ok(Check { mismatches, checked: here.len(), uncheckable: None })
}
