//! A stage's own inputs: its scene fields and the decor folder it loads. The world seed is
//! [`crate::stagekit::StageCtx::world_seed`].
//!
//! The *walk* is what differs between stages and stays in each stage module. The monument folders, whose rule arrays live in a
//! different dump from their scalars, are in [`super::folders`].
//!
//! Nothing in here parses a whole dump. See [`super::slice`] for why, and for the cache that makes a
//! per-boundary `worldgen-lab stage` process affordable.

use std::path::{Path, PathBuf};

use super::slice;
use super::Prefab;
use crate::formats::json::Value;
use crate::prefab::monument::MonumentPrefab;
use crate::unity::quat;
use crate::unity::{self, v3};
use crate::{prefab::decor_component, prefab::terrain_checks, prefab::terrainanchor, prefab::terrainmodifier};

/// The stage's single `ResourceFolder`. The monument stages, which pack several into one string,
/// split it themselves.
pub(crate) fn resource_folder(fields: &Value) -> Result<&str, String> {
    fields
        .get("ResourceFolder")
        .and_then(Value::string)
        .ok_or_else(|| "stage has no ResourceFolder".to_string())
}

/// The nearest copy of an asset-state dump — `decor.json`, `assetrules.json`.
///
/// These hold prefab *asset* properties, so they do not vary with world size or seed and the one
/// capture that has them answers for every trace. The `-all2` traces carry none, so a sibling is
/// used; this is a directory stat per sibling and the file that answered is printed, not a walk that
/// reads gigabytes to find out (PORT-STATUS §C).
///
/// They *do* vary with the game build, so a sibling of the trace's procgen wins over sort order —
/// see [`crate::formats::runstate::same_build_first`]. `pin` (`Inputs::rules_pin`, `MAPX_RULES_TRACE`) names a directory outright
/// and beats both.
pub(crate) fn sibling_dump(trace: &Path, pin: Option<&Path>, file: &str) -> Result<PathBuf, String> {
    let local = trace.join(file);
    if local.is_file() {
        return Ok(local);
    }
    if let Some(pin) = pin {
        let dir = if pin.is_dir() { pin } else { pin.parent().unwrap_or(Path::new(".")) };
        let candidate = dir.join(file);
        if candidate.is_file() {
            return Ok(candidate);
        }
    }
    let parent = trace.parent().ok_or("trace has no parent directory")?;
    let mut siblings: Vec<PathBuf> = std::fs::read_dir(parent)
        .map_err(|e| format!("{}: {e}", parent.display()))?
        .filter_map(|entry| entry.ok().map(|entry| entry.path().join(file)))
        .filter(|candidate| candidate.is_file())
        .collect();
    siblings.sort();
    crate::formats::runstate::same_build_first(trace, &mut siblings);
    siblings
        .into_iter()
        .next()
        .ok_or_else(|| format!("no {file} in {} or any sibling trace", trace.display()))
}

/// `Mathf.RoundToInt(ObjectDensity * size.x * size.z * 1E-06f)` — one expression with no `float`
/// local, so it evaluates wide and narrows once at the `RoundToInt(float)` call, which then rounds
/// half to even. `1E-06f` is not exactly 1e-6, and both facts are observable: at size 4500 with
/// `ObjectDensity = 1250` the wide product is 25312.49993…, which narrows to exactly 25312.5f and
/// ties **down** to 25312. An f32 chain or a `round()` would give 25313 and shift every draw after
/// the first site.
pub(crate) fn site_count(object_density: f32, size_x: f32, size_z: f32) -> i32 {
    unity::round_to_int(
        (object_density as f64 * size_x as f64 * size_z as f64 * 1E-06f32 as f64) as f32,
    )
}

/// `SpawnFilterMode`, written by the probe as either a name list or a bare `-1`. Absent is `-1`;
/// an unknown flag name is an error.
pub(crate) fn try_filter_mode(value: Option<&Value>) -> Result<i32, String> {
    const MODES: [(&str, i32); 3] = [
        ("PivotPoint", super::PIVOT_POINT),
        ("TerrainAnchorPoints", super::TERRAIN_ANCHOR_POINTS),
        ("TerrainCheckPoints", super::TERRAIN_CHECK_POINTS),
    ];
    match value.and_then(Value::string) {
        None => Ok(-1),
        Some(text) => crate::terrain::flags::parse(text, &MODES),
    }
}

/// The folder's `Prefab.Load` array, in dump order, with each record repeated `count` times —
/// `GetRandom` indexes this, so a missing duplicate shifts every later draw's meaning. Empty when
/// `config`'s prefab filter removes every member.
pub(crate) fn load_prefabs(
    rules: &Path,
    folder: &str,
    config: &crate::runtime::config::WorldConfig,
) -> Result<Vec<Prefab>, String> {
    crate::say!("  rules  {}", rules.display());
    let loaded_from = format!("assets/bundled/prefabs/autospawn/{folder}/");
    let dumped = slice::records(rules, &slice::folder_needle(&loaded_from))?;
    let mut loaded: Vec<&MonumentPrefab> =
        dumped.iter().filter(|p| p.loaded_from == loaded_from).collect();
    if loaded.is_empty() {
        return Err(format!("{}: no prefab loaded from {loaded_from}", rules.display()));
    }
    loaded.retain(|p| config.allows(folder, &p.name));
    // An uncaptured rule set reads as "no rules" and would place far too much, silently.
    if let Some(prefab) = loaded.iter().find(|p| !p.rules_captured) {
        return Err(format!("{}: rules were not captured", prefab.name));
    }

    loaded
        .iter()
        .flat_map(|p| std::iter::repeat_n(*p, p.count.unwrap_or(1)))
        .map(|p| {
            Ok(Prefab {
                id: p.id,
                name: p.name.clone(),
                local_rotation: quat::quat(
                    p.local_rotation[0],
                    p.local_rotation[1],
                    p.local_rotation[2],
                    p.local_rotation[3],
                ),
                local_scale: v3(p.local_scale[0], p.local_scale[1], p.local_scale[2]),
                priority: p.rank.priority,
                decor: decor_component::read(&p.rules["decorComponents"])?,
                terrain_filters: terrain_checks::read_filters(&p.rules["terrainFilters"])?,
                terrain_anchors: terrainanchor::read(&p.rules["terrainAnchors"])?,
                terrain_checks: terrain_checks::read_checks(&p.rules["terrainChecks"]),
                modifiers: terrainmodifier::read_for(&p.rules["terrainModifiers"], &p.name)?,
                has_unported_rules: !p.rules["waterChecks"].is_empty(),
                env_checks: crate::prefab::envvolume::read_checks(&p.rules["environmentVolumeChecks"])?,
                socket_male: p.decor_socket_male.map(|c| v3(c[0], c[1], c[2])),
                socket_female: p.decor_socket_female.map(|c| v3(c[0], c[1], c[2])),
                has_place_cliff_parameters: p.has_place_cliff_parameters,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests;
