//! The prefab library's root-relative `pathConnects`, read from any `monuments.json` in the collection.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::formats::json::{self, Value};
use crate::stagekit::monument::rules;
use crate::unity::quat;
use crate::unity::{v3, Vec3};

use super::Connect;

/// The connector's position relative to the prefab root.
///
/// `$localPosition` for a direct child, where it IS that position and matches the game bit for bit
/// (`$rootPosition` does not); `$rootPosition` for a nested connector, where `$localPosition` drops
/// the intermediate parent's offset and lands metres off (`fishing_village_b`'s Power connect). The
/// two agree to float noise exactly when the connector is not nested.
fn root_relative(local: Vec3, root: Option<Vec3>) -> Vec3 {
    match root {
        Some(root) if (root - local).magnitude() > 1e-3 => root,
        _ => local,
    }
}

/// The prefab library's `pathConnects`, which are static prefab data rather than per-run state: any
/// `monuments.json` in the trace collection answers for any trace. Traces captured with
/// `-AllStages` do not carry one of their own.
///
/// `wanted` is what makes this affordable, not an optimisation detail: the collection holds
/// gigabyte-sized dumps and parsing them all costs minutes. Two bounds, both of which leave the
/// answer identical because first-file-wins already means a later candidate is consulted only for a
/// name no earlier one carried:
///
/// - stop as soon as every wanted name is covered, which the trace's own 2 MB capture normally does
///   on the first candidate — `pathConnects` is walked off the prefab's transform, so it is present
///   even in a dump written with `MAPX_MONUMENT_RULES=0`;
/// - split the top-level array by byte scan and hand the JSON parser only the objects that mention a
///   wanted name, rather than parsing a gigabyte to read a few hundred KB of it.
pub(super) fn prefab_connects(
    trace: &Path,
    wanted: &[String],
) -> Result<HashMap<String, Vec<Connect>>, String> {
    let mut candidates: Vec<PathBuf> = vec![trace.join("monuments.json")];
    if let Some(collection) = trace.parent() {
        let mut siblings: Vec<PathBuf> = std::fs::read_dir(collection)
            .map_err(|e| format!("{}: {e}", collection.display()))?
            .filter_map(|entry| entry.ok().map(|e| e.path().join("monuments.json")))
            .filter(|path| path.exists())
            .collect();
        siblings.sort();
        crate::formats::runstate::same_build_first(trace, &mut siblings);
        candidates.extend(siblings.into_iter().filter(|path| path.parent() != Some(trace)));
    }

    // A `scene` record without `pathConnectsFrom: asset` was read back off a placed instance and
    // carries its rotation's InverseTransform noise — several ulps of forward. Held
    // aside while same-build candidates remain, so a newer capture's asset-sourced copy wins.
    let want = crate::formats::runstate::procgen(trace);
    let mut readback: HashMap<String, Vec<Connect>> = HashMap::new();
    let mut library: HashMap<String, Vec<Connect>> = HashMap::new();
    for candidate in candidates.iter().filter(|path| path.exists()) {
        if library.len() == wanted.len() {
            break;
        }
        let same_build = want.is_some() && candidate.parent().and_then(crate::formats::runstate::procgen) == want;
        if !same_build && library.len() + readback.keys().filter(|n| !library.contains_key(*n)).count() == wanted.len() {
            break;
        }
        let text = std::fs::read_to_string(candidate)
            .map_err(|e| format!("{}: {e}", candidate.display()))?;
        for slice in rules::objects(&text) {
            // A textual hit is a candidate, not a match — a record's serialised attribute table
            // mentions prefab paths of its own — so the name is re-checked after parsing, the same
            // way `rules::scan` does it.
            if !wanted.iter().any(|name| slice.contains(name.as_str())) {
                continue;
            }
            let entry =
                json::parse(slice).map_err(|e| format!("{}: {e}", candidate.display()))?;
            let name = entry.get("name").and_then(Value::string).unwrap_or_default().to_string();
            if library.contains_key(&name) || !wanted.contains(&name) {
                continue;
            }
            let connects = entry
                .get("pathConnects")
                .map(Value::array)
                .unwrap_or_default()
                .iter()
                .filter_map(|connect| {
                    let kind = connect.get("Type").and_then(Value::string)?.to_string();
                    let vector = |key: &str| {
                        let at = |axis: &str| {
                            connect.path(&format!("{key}.{axis}")).and_then(Value::f32)
                        };
                        Some(v3(at("x")?, at("y").unwrap_or(0.0), at("z").unwrap_or(0.0)))
                    };
                    Some(Connect {
                        kind,
                        position: root_relative(vector("$localPosition")?, vector("$rootPosition")),
                        forward: vector("$rootForward").unwrap_or(v3(0.0, 0.0, 1.0)),
                        local_rotation: {
                            let at = |axis: &str| {
                                connect.path(&format!("$rootRotation.{axis}")).and_then(Value::f32)
                            };
                            Some(quat::quat(at("x")?, at("y")?, at("z")?, at("w")?))
                        },
                    })
                })
                .collect();
            let instance = entry.get("source").and_then(Value::string) == Some("scene")
                && entry.get("pathConnectsFrom").and_then(Value::string) != Some("asset");
            if instance {
                readback.entry(name).or_insert(connects);
            } else {
                library.insert(name, connects);
            }
        }
    }
    for (name, connects) in readback {
        library.entry(name).or_insert(connects);
    }
    // `!wanted.is_empty()`: a landmarks entry with no `name` leaves nothing to look up, and erroring
    // there would turn a nameless monument into a missing-corpus report.
    if library.is_empty() && !wanted.is_empty() {
        return Err(format!(
            "no monuments.json beside or under {} — the layout stages need the prefab library's \
             TerrainPathConnect positions",
            trace.display()
        ));
    }
    Ok(library)
}
