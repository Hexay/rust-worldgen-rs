//! The placement oracle for the object tier: which prefab a stage spawned, where, and how turned.
//!
//! Several stages move no layer at either size, so the eight-map diff cannot see them at all
//! (CAPTURE-GAPS §3). Most of those build Unity meshes and spawn nothing, so this does not reach
//! them either — but everything that reaches `World.AddPrefab` lands in a dump that every capture
//! already carries — [`crate::formats::spawns`], which says why that dump.
//!
//! ## Attribution
//!
//! `spawnTimings` records no stage. What it records is spawn order, which *is* stage order, and the
//! asset path. Each placer declares the folders it spawns from in its own `stages.jsonl` fields, so
//! a record belongs to the stage that owns its folder. The records in no declared folder are the
//! dungeon cell folders, which `GenerateDungeonGrid`/`GenerateDungeonBase` declare under different
//! field names (CAPTURE-GAPS §7a).
//!
//! Three folders are claimed by two instances of one class — `decor/cliff_coastal`,
//! `decor/v3_rock_formations_large`, `decor/v3_rock_formations_small`. Spawn order separates those,
//! but this refuses them instead: an ambiguous claim is a wrong score waiting to happen, and no
//! stage that needs one is ported.

use std::collections::BTreeMap;
use std::path::Path;

use crate::formats::json::{self, Value};
use crate::formats::spawns::{read, Spawned};
use crate::unity::quat::{quat, Quat};
use crate::unity::Vec3;

const AUTOSPAWN: &str = "assets/bundled/prefabs/autospawn/";

/// The folder a spawn came from, as a stage's fields spell it — no `autospawn/` prefix.
pub(crate) fn folder_of(name: &str) -> &str {
    let folder = name.rsplit_once('/').map(|(head, _)| head).unwrap_or(name);
    folder.strip_prefix(AUTOSPAWN).unwrap_or(folder)
}

/// The spawns belonging to `folders`, in spawn order.
///
/// Refuses rather than guesses when another stage instance in the same capture declares one of the
/// same folders: two stages sharing a folder can only be separated by spawn order, and nothing that
/// needs that is ported.
pub fn truth(trace: &Path, folders: &[String]) -> Result<Vec<Spawned>, String> {
    let owners = declared_folders(trace)?;
    for folder in folders {
        if let Some(instances) = owners.get(folder.as_str()) {
            if instances.len() > 1 {
                return Err(format!(
                    "folder '{folder}' is declared by {} stage instances ({}) — attribution by \
                     folder is ambiguous and spawn order is not modelled here",
                    instances.len(),
                    instances.join(", ")
                ));
            }
        }
    }

    let wanted: Vec<&str> = folders.iter().map(String::as_str).collect();
    Ok(read(trace)?
        .into_iter()
        .filter(|spawn| wanted.contains(&folder_of(&spawn.name)))
        .collect())
}

/// Folder to the stage instances that declare it, from `stages.jsonl`.
fn declared_folders(trace: &Path) -> Result<BTreeMap<String, Vec<String>>, String> {
    let path = trace.join("stages.jsonl");
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;

    let mut owners: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let record = json::parse(line).map_err(|e| format!("{}: {e}", path.display()))?;
        if record.get("kind").and_then(Value::string) != Some("stage") {
            continue;
        }
        let fields = record.get("fields");
        let who = format!(
            "{} \"{}\"",
            record.get("type").and_then(Value::string).unwrap_or("?"),
            fields.and_then(|f| f.get("Description")).and_then(Value::string).unwrap_or_default()
        );

        let mut add = |folder: &str| {
            let folder = folder.trim().trim_matches('/').to_lowercase();
            if folder.is_empty() {
                return;
            }
            let slot = owners.entry(folder).or_default();
            if !slot.contains(&who) {
                slot.push(who.clone());
            }
        };
        for key in ["Start", "End", "Side", "Path"] {
            for object in fields.and_then(|f| f.get(key)).map(Value::array).unwrap_or(&[]) {
                if let Some(folder) = object.get("Folder").and_then(Value::string) {
                    add(folder);
                }
            }
        }
        if let Some(resource) = fields.and_then(|f| f.get("ResourceFolder")).and_then(Value::string) {
            resource.split(',').for_each(&mut add);
        }
    }
    Ok(owners)
}

/// Reports how many spawns differ in each field, and names the first of each.
///
/// Per field rather than as one count, because the three failure modes read nothing alike: a wrong
/// `id` means the walk drew the wrong prefab, a wrong `position` means it stood in the wrong place,
/// and a wrong `rotation` with everything else exact is almost always the `eulerAngles` round trip.
/// A sign flip on all four rotation components is `q` against `-q` — the same rotation, and exactly
/// what a trip through euler canonicalises.
///
/// `blame` (`MAPX_SPAWN_BLAME`) prints every differing spawn, not just the first — the blame table
/// this project's method asks for before a fix. Off by default because a stage with 800 bad spawns
/// would bury the sweep table.
pub fn diff(ours: &[Spawned], truth: &[Spawned], blame: bool) -> usize {
    if ours.len() != truth.len() {
        println!("  prefabs   COUNT  {} spawned, expected {}", ours.len(), truth.len());
        return 1;
    }

    let mut counts = [0usize; 4];
    let mut first: [Option<String>; 4] = [None, None, None, None];
    let label = |s: &Spawned| s.name.rsplit('/').next().unwrap_or(&s.name).to_string();
    for (index, (a, b)) in ours.iter().zip(truth).enumerate() {
        let mut note = |slot: usize, message: String| {
            counts[slot] += 1;
            let line = format!("spawn {index} ({}): {message}", label(b));
            if blame {
                println!("  blame  {line}");
            }
            if first[slot].is_none() {
                first[slot] = Some(line);
            }
        };
        if a.id != b.id {
            note(0, format!("id {}, expected {}", a.id, b.id));
            continue;
        }
        let axes = differing_axes(a.position, b.position);
        if !axes.is_empty() {
            note(1, format!("position {} — {:?} vs {:?}", axes.join(", "), a.position, b.position));
        }
        let axes = differing_axes(a.scale, b.scale);
        if !axes.is_empty() {
            note(2, format!("scale {} — {:?} vs {:?}", axes.join(", "), a.scale, b.scale));
        }
        if rotation_differs(a.rotation, b.rotation) {
            // Naming the cause, because these three read nothing alike. A claim that is not pure
            // yaw never went through the round trip at all — `Quat::euler_angles_yaw` refuses it —
            // so it is the pre-`AddPrefab` rotation and needs the general ZXY extractor at
            // `0x18058cea0`. A negated quaternion is `q` against `-q`, the same rotation, which is
            // one of the things a trip through euler canonicalises.
            let kind = if a.rotation.x != 0.0 || a.rotation.z != 0.0 {
                "is not pure yaw, so it never round-tripped — needs the general ZXY extractor"
            } else if !rotation_differs(
                quat(-a.rotation.x, -a.rotation.y, -a.rotation.z, -a.rotation.w),
                b.rotation,
            ) {
                "is the negated quaternion"
            } else {
                "differs"
            };
            note(3, format!("rotation {kind}, {:?} vs {:?}", a.rotation, b.rotation));
        }
    }

    let total: usize = counts.iter().sum();
    if total == 0 {
        println!("  prefabs   EXACT  ({} spawns)", ours.len());
        return 0;
    }
    for (slot, field) in ["id", "position", "scale", "rotation"].iter().enumerate() {
        if counts[slot] > 0 {
            println!(
                "  prefabs   {} of {} spawns differ in {field}; first {}",
                counts[slot],
                ours.len(),
                first[slot].as_deref().unwrap_or("")
            );
        }
    }
    1
}

fn rotation_differs(a: Quat, b: Quat) -> bool {
    [(a.x, b.x), (a.y, b.y), (a.z, b.z), (a.w, b.w)]
        .iter()
        .any(|(x, y)| x.to_bits() != y.to_bits())
}

/// Every axis that differs, with how many ulps, `to_bits()` rather than `==`: `-0.0 == 0.0` is true
/// and a reproduced NaN would score as a miss.
///
/// **All of them, not the first.** Reporting only the first invents patterns ("the error is always
/// in z") — and a false clue about where a bug is costs more than no clue.
fn differing_axes(ours: Vec3, theirs: Vec3) -> Vec<String> {
    [("x", ours.x, theirs.x), ("y", ours.y, theirs.y), ("z", ours.z, theirs.z)]
        .into_iter()
        .filter(|(_, a, b)| a.to_bits() != b.to_bits())
        .map(|(axis, a, b)| {
            let ulps = a.to_bits() as i64 - b.to_bits() as i64;
            format!("{axis} {ulps:+} ulp")
        })
        .collect()
}

#[cfg(test)]
mod tests;
