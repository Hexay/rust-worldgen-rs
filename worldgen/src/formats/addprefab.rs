//! `Serialization.AddPrefab` — the `.map`'s prefab section, as a stage claims it.
//!
//! ```csharp
//! // World.AddPrefab
//! Serialization.AddPrefab(category, prefab.ID, position, rotation, scale);   // <- this module
//! if (!Cached) {
//!     rotation = Quaternion.Euler(rotation.eulerAngles);
//!     SpawnPrefab(category, prefab, position, rotation, scale);              // <- crate::oracle::spawndump
//! }
//! ```
//!
//! So this and [`crate::oracle::spawndump`] bracket the same call and are **not** interchangeable. The
//! serialised record keeps the *raw* rotation and stores it as `rotation.eulerAngles` in degrees,
//! because `ProtoBuf.PrefabData.rotation` is a `VectorData`; `spawnTimings` keeps the quaternion
//! that came back out of the round trip. A stage that claims one where the other is expected scores
//! a rotation miss on every record and nothing else, which is the shape to recognise.
//!
//! [`Added::new`] takes the raw quaternion and is the single place the port spells that conversion,
//! so a stage cannot accidentally serialise a post-round-trip rotation.
//!
//! # Category
//!
//! Not derivable from the prefab — it is a `World.AddPrefab` argument, one literal per call site in
//! the decompiled source:
//!
//! | category | callers |
//! |---|---|
//! | `Decor` | `PlaceDecorUniform`, `PlaceDecorValueNoise`, `PlaceDecorWhiteNoise`, `PlaceCliffs`, `PlaceCliffsUniform` |
//! | `Monument` | `PlaceMonuments`, `PlaceMonumentsOffshore`, `PlaceMonumentsRoadside`, `MonumentNode` |
//! | `Dungeon` | `GenerateDungeonGrid` |
//! | `DungeonBase` | `GenerateDungeonBase` |
//! | *the path's `Name`* | `PathList.SpawnAlong`, `PathList.SpawnSide` |
//!
//! The last row is why this is a `String` and not an enum: `Road 0` is a path name, so the set is
//! open and a size change adds members.

use std::path::Path;

use crate::formats::json::{self, Value};
use crate::formats::mapfile::{PrefabData, Vector};
use crate::unity::quat::Quat;
use crate::unity::{v3, Vec3};

#[cfg(test)]
mod tests;

/// One `Serialization.AddPrefab`, which is exactly one `.map` `PrefabData`.
#[derive(Clone, Debug)]
pub struct Added {
    pub category: String,
    pub(crate) id: u32,
    pub(crate) position: Vec3,
    /// `rotation.eulerAngles`, **degrees** — what the `.map` holds, not a quaternion.
    pub(crate) euler: Vec3,
    /// The quaternion `AddPrefab` was handed, kept BESIDE the euler rather than instead of it.
    ///
    /// The `.map` can only carry the euler, but the spawned `Transform` keeps the quaternion, and
    /// anything reading the placed object's pose — `ProcessProceduralObjects` casting a ray at a
    /// collider under it — sees that and not a round trip through three degrees. `None` when the
    /// record came from a `.map` or a dump, which is the honest answer: the quaternion is not in
    /// either file and reconstructing one from the euler would hide the loss rather than report it.
    pub(crate) rotation: Option<Quat>,
    pub(crate) scale: Vec3,
}

impl Added {
    /// The root `Transform` the spawn becomes. `World.AddPrefab` does
    /// `rotation = Quaternion.Euler(rotation.eulerAngles)` BEFORE `SpawnPrefab`, so the placer's own
    /// quaternion never reaches the Transform — the euler round trip does, normalised as the
    /// Transform stores it. See [`Quat::normalize_on_store`].
    pub(crate) fn transform_root(&self) -> crate::formats::bake::height_maps::Level {
        crate::formats::bake::height_maps::Level {
            rotation: Quat::euler(self.euler.x, self.euler.y, self.euler.z).normalize_on_store(),
            scale: self.scale,
            position: self.position,
        }
    }

    /// The call as a stage makes it: `rotation` is the raw pre-round-trip quaternion, the one
    /// `Serialization.AddPrefab` is handed.
    pub(crate) fn new(category: &str, id: u32, position: Vec3, rotation: Quat, scale: Vec3) -> Added {
        Added {
            category: category.to_string(),
            id,
            position,
            euler: rotation.euler_angles(),
            rotation: Some(rotation),
            scale,
        }
    }

    pub fn to_map(&self) -> PrefabData {
        let vector = |v: Vec3| Vector { x: v.x, y: v.y, z: v.z };
        PrefabData {
            category: self.category.clone(),
            id: self.id,
            position: vector(self.position),
            rotation: vector(self.euler),
            scale: vector(self.scale),
        }
    }

    pub fn from_map(data: &PrefabData) -> Added {
        let vector = |v: Vector| v3(v.x, v.y, v.z);
        Added {
            category: data.category.clone(),
            id: data.id,
            position: vector(data.position),
            euler: vector(data.rotation),
            rotation: None,
            scale: vector(data.scale),
        }
    }
}

/// Every `AddPrefab` in the run, in call order, from the probe's `prefabs.json`.
///
/// The same list the `.map` carries — `WorldSerialization.AddPrefab` appends to the very list the
/// file is written from — which is what makes it usable to score a single stage without emitting a
/// whole map. `lab/mapfile.rs`'s rebuild check is what establishes the two are the same; do not
/// trust this as an oracle on a build where that check has not been run.
pub fn read(trace: &Path) -> Result<Vec<Added>, String> {
    let path = trace.join("prefabs.json");
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let root = json::parse(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    let entries = root.array();
    if entries.is_empty() {
        return Err(format!("{} holds no prefab records", path.display()));
    }
    Ok(entries
        .iter()
        .map(|entry| {
            let vector = |key: &str| {
                entry.get(key).and_then(Value::vec3).map(|c| v3(c[0], c[1], c[2])).unwrap_or_default()
            };
            Added {
                category: entry.get("category").and_then(Value::string).unwrap_or_default().to_string(),
                id: entry.get("id").and_then(Value::i64).unwrap_or(0) as u32,
                position: vector("position"),
                // Already `eulerAngles` on disk: the probe serialises the PrefabData, not the
                // quaternion it was built from.
                euler: vector("rotation"),
                rotation: None,
                scale: vector("scale"),
            }
        })
        .collect())
}

/// The records of one category, in call order.
///
/// Per category rather than over the whole list because that is the only slicing the port can
/// reproduce with partial coverage: an unported stage drops its own records and shifts every later
/// index, but it cannot shift the *within-category* index of a category no unported stage writes to.
pub fn of_category<'a>(all: &'a [Added], category: &str) -> Vec<&'a Added> {
    all.iter().filter(|added| added.category == category).collect()
}

/// Every category in the list, in first-appearance order, with how many records it holds.
pub fn categories(all: &[Added]) -> Vec<(String, usize)> {
    let mut out: Vec<(String, usize)> = Vec::new();
    for added in all {
        match out.iter_mut().find(|(name, _)| *name == added.category) {
            Some((_, count)) => *count += 1,
            None => out.push((added.category.clone(), 1)),
        }
    }
    out
}

/// What the oracle being compared against is able to record.
///
/// `prefabs.json` is `Bits`: since `NegativeZeroConverter` it writes `-0.0` and a `-0.0` claimed
/// where it holds `0.0` is a real miss.
///
/// A `.map` is `Serialised`, and this is a property of the container rather than a tolerance. The
/// writer emits a vector component only when it is non-zero — `if (v.x != 0f)` — and `-0.0 != 0.0`
/// is false in IEEE, so both signs of zero are the same *absent field* in the file. Comparing bits
/// there reports misses that no byte of output can express.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fidelity {
    Bits,
    Serialised,
}

/// How many of `ours` differ, per field, with the first of each named.
///
/// Per field for the same reason [`crate::oracle::spawndump::diff`] is: a wrong `id` means the walk drew the
/// wrong prefab, a wrong `position` means it stood in the wrong place, and a wrong `euler` with
/// everything else exact is the round-trip convention rather than the placement.
pub fn diff(label: &str, ours: &[&Added], truth: &[&Added], fidelity: Fidelity) -> usize {
    if ours.len() != truth.len() {
        println!("  prefab {label:12} COUNT  {} claimed, the .map holds {}", ours.len(), truth.len());
        return 1;
    }
    let mut counts = [0usize; 4];
    let mut first: [Option<String>; 4] = [None, None, None, None];

    for (index, (a, b)) in ours.iter().zip(truth).enumerate() {
        let mut note = |slot: usize, message: String| {
            counts[slot] += 1;
            if first[slot].is_none() {
                first[slot] = Some(format!("{label} {index}: {message}"));
            }
        };
        if a.id != b.id {
            note(0, format!("id {}, expected {}", a.id, b.id));
            continue;
        }
        for (slot, field, ours, theirs) in [
            (1, "position", a.position, b.position),
            (2, "rotation", a.euler, b.euler),
            (3, "scale", a.scale, b.scale),
        ] {
            let axes = differing_axes(ours, theirs, fidelity);
            if !axes.is_empty() {
                note(slot, format!("{field} {} — {ours:?} vs {theirs:?}", axes.join(", ")));
            }
        }
    }

    if counts.iter().sum::<usize>() == 0 {
        println!("  prefab {label:12} EXACT  ({} records)", ours.len());
        return 0;
    }
    for (slot, field) in ["id", "position", "rotation", "scale"].iter().enumerate() {
        if counts[slot] > 0 {
            println!(
                "  prefab {label:12} {} of {} differ in {field}; first {}",
                counts[slot],
                ours.len(),
                first[slot].as_deref().unwrap_or("")
            );
        }
    }
    1
}

/// Every axis that differs, with how many ulps. `to_bits` rather than `==`, so under
/// [`Fidelity::Bits`] a `-0.0` against a `0.0` is a miss — which is the whole point at
/// `PrefabData.rotation`, where a pure-yaw rotation leaves signed zeroes in x and z.
fn differing_axes(ours: Vec3, theirs: Vec3, fidelity: Fidelity) -> Vec<String> {
    let same = |a: f32, b: f32| match fidelity {
        Fidelity::Bits => a.to_bits() == b.to_bits(),
        Fidelity::Serialised => a.to_bits() == b.to_bits() || (a == 0.0 && b == 0.0),
    };
    [("x", ours.x, theirs.x), ("y", ours.y, theirs.y), ("z", ours.z, theirs.z)]
        .into_iter()
        .filter(|(_, a, b)| !same(*a, *b))
        .map(|(axis, a, b)| format!("{axis} {:+} ulp", a.to_bits() as i64 - b.to_bits() as i64))
        .collect()
}
