//! Reading `landmarks.json` — the snapshot of `TerrainMeta.Path.Monuments` and
//! `Path.DungeonGridEntrances` as they stood when a stage began.
//!
//! These accumulate across every earlier monument stage, so they are an *input* to a stage rather
//! than something it can rebuild. Per-stage RNG independence does not extend to the score: two
//! stages with identical seeds and maps score differently if the monument list differs.

use std::fs;
use std::path::Path;

use crate::stagekit::monument::distanceinfo::Placed;
use crate::unity::gjk::Obb;
use crate::formats::json::{self, Value};
use crate::unity::quat::quat;
use crate::unity::v3;

/// Each placed monument's name and the box `PlaceWaterTreatmentPipes.CheckMonuments` builds from
/// it: `OBB(transform.position, transform.rotation, Bounds(Bounds.center, Bounds.size * 2f))`.
///
/// Built from the dumped `position`/`rotation`/`bounds` rather than from `obbBounds`, because that
/// is what `CheckMonuments` reads — and because the box is twice the size, so the monument's own
/// one cannot be reused. A monument whose `Bounds.size` is zero is skipped, exactly as there.
pub(crate) fn boxes(path: &Path) -> Result<Vec<(String, Obb)>, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let root = json::parse(&text).map_err(|e| format!("{}: {e}", path.display()))?;

    let mut result = Vec::new();
    for entry in root.get("monuments").map(Value::array).unwrap_or_default() {
        let name = entry.get("name").and_then(Value::string).unwrap_or_default().to_string();
        let (Some(position), Some(rotation)) =
            (entry.get("position").and_then(Value::vec3), entry.get("rotation"))
        else {
            continue;
        };
        let at = |i: usize, key: &str| {
            rotation.array().get(i).and_then(Value::f32).or_else(|| rotation.get(key).and_then(Value::f32))
        };
        let (Some(center), Some(size)) = (
            entry.path("bounds.center").and_then(Value::vec3),
            entry.path("bounds.size").and_then(Value::vec3),
        ) else {
            continue;
        };
        if size == [0.0, 0.0, 0.0] {
            continue;
        }
        let rotation = quat(
            at(0, "x").unwrap_or(0.0),
            at(1, "y").unwrap_or(0.0),
            at(2, "z").unwrap_or(0.0),
            at(3, "w").unwrap_or(1.0),
        );
        let bounds = crate::unity::gjk::Bounds::from_size(
            v3(center[0], center[1], center[2]),
            v3(size[0] * 2.0, size[1] * 2.0, size[2] * 2.0),
        );
        result.push((name, Obb::unscaled(v3(position[0], position[1], position[2]), rotation, bounds)));
    }
    Ok(result)
}

/// The derived counterpart of [`boxes`] — the same pairs, from this run's own spawns.
///
/// `landmarks.json` is a snapshot of a list the game accumulated, so with no capture it is rebuilt
/// from the `AddPrefab` calls that would have filled it: the position and the `Quaternion.Euler`
/// round trip are the spawn's, and `Bounds` comes from `monumentInfo` in the rules dump, which is
/// static prefab data.
///
/// **The box is twice `Bounds.size`, and that is not shared with the distance gates.**
/// [`crate::stages::monument_terrain::select`]'s derivation builds an *undoubled* box from the same
/// two fields, because `obbBounds` is what those gates read while `CheckMonuments` reads this. The
/// duplication between the two is deliberate: collapsing it would silently halve one caller's test
/// volume, and a half-size box rejects nothing it should — see [`boxes`]'s note.
pub(crate) fn derived_boxes(ctx: &crate::stagekit::StageCtx) -> Result<Vec<(String, Obb)>, String> {
    let rules = ctx.asset_rules()?;
    let mut names: Vec<String> = ctx
        .spawns
        .iter()
        .filter(|spawn| spawn.category == "Monument")
        .filter_map(|spawn| rules.by_id(spawn.id).map(|prefab| prefab.name.clone()))
        .collect();
    names.sort();
    names.dedup();
    if names.is_empty() {
        return Ok(Vec::new());
    }
    let info = crate::stagekit::monument::rules::read(ctx.trace, ctx.inputs.rules_pin(),&names)?;

    let mut result = Vec::new();
    for spawn in ctx.spawns.iter().filter(|spawn| spawn.category == "Monument") {
        let Some(prefab) = rules.by_id(spawn.id) else { continue };
        let Some(record) = info.get(&prefab.name) else { continue };
        let field = |key: &str| {
            record
                .path(&format!("monumentInfo.Bounds.{key}"))
                .and_then(Value::vec3)
                .map(|c| v3(c[0], c[1], c[2]))
                .unwrap_or_default()
        };
        let size = field("size");
        // A zero-size monument contributes no box, exactly as `boxes` skips one.
        if size.x == 0.0 && size.y == 0.0 && size.z == 0.0 {
            continue;
        }
        let bounds =
            crate::unity::gjk::Bounds::from_size(field("center"), v3(size.x * 2.0, size.y * 2.0, size.z * 2.0));
        let rotation = crate::unity::quat::Quat::euler(spawn.euler.x, spawn.euler.y, spawn.euler.z);
        result.push((prefab.name.clone(), Obb::unscaled(spawn.position, rotation, bounds)));
    }
    Ok(result)
}

pub fn read(path: &Path) -> Result<Placed, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let root = json::parse(&text).map_err(|e| format!("{}: {e}", path.display()))?;

    let mut placed = Placed::default();
    for entry in root.get("monuments").map(Value::array).unwrap_or_default() {
        placed
            .names
            .push(entry.get("name").and_then(Value::string).unwrap_or_default().to_string());
        let obb = entry.get("obbBounds").ok_or("monument entry has no obbBounds")?;
        let position = obb.get("position").and_then(Value::vec3).ok_or("obbBounds has no position")?;
        let extents = obb.get("extents").and_then(Value::vec3).ok_or("obbBounds has no extents")?;
        let rotation = obb.get("rotation").ok_or("obbBounds has no rotation")?;
        let component = |at: usize, name: &str| {
            rotation
                .array()
                .get(at)
                .and_then(Value::f32)
                .or_else(|| rotation.get(name).and_then(Value::f32))
                .ok_or_else(|| format!("obbBounds rotation has no {name}"))
        };
        let rotation =
            quat(component(0, "x")?, component(1, "y")?, component(2, "z")?, component(3, "w")?);
        let position = v3(position[0], position[1], position[2]);
        let extents = v3(extents[0], extents[1], extents[2]);
        let axis = |name: &str| obb.get(name).and_then(Value::vec3).map(|a| v3(a[0], a[1], a[2]));
        // Older snapshots carry only the three constructor arguments, so the axes are re-derived
        // there; a snapshot that dumped them is taken at its word. See [`Obb::from_fields`].
        placed.monuments.push(match (axis("forward"), axis("right"), axis("up")) {
            (Some(forward), Some(right), Some(up)) => Obb::from_fields(
                position,
                extents,
                rotation,
                forward,
                right,
                up,
                obb.get("reject").and_then(Value::f32).unwrap_or_else(|| extents.sqr_magnitude()),
            ),
            _ => Obb::from_parts(position, extents, rotation),
        });
    }

    // `DungeonGridInfo.SqrDistance(Vector3)` reads the transform position and nothing else.
    for entry in root.get("dungeonGridEntrances").map(Value::array).unwrap_or_default() {
        let position =
            entry.get("position").and_then(Value::vec3).ok_or("dungeon entrance has no position")?;
        placed.dungeon_entrances.push(v3(position[0], position[1], position[2]));
    }

    Ok(placed)
}
