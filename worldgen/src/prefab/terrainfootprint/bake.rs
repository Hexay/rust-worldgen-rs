//! The per-prefab `TerrainFootprint` library — `MAPX_FOOTPRINTS`, from
//! `prefabbake --write-footprints`.
//!
//! Keyed on the asset path lowercased, the spelling `assetrules`' `FindPrefabNames` uses, exactly as
//! [`crate::formats::bake::height_maps`] is — the bake's key is the scene root's `m_Name`, which is that path as
//! authored.
//!
//! **A prefab with no row has no footprint, and that is a real answer**, not a missing one: 23
//! footprints exist across the whole bundle and every other prefab genuinely carries none.
//! `Attribute.Find<T>` returns the FIRST registered, so a row with several takes index 0 — the bake
//! emits them in the game's own registration order.

use std::collections::HashMap;
use std::path::Path;

use crate::formats::bake::fields;
use crate::formats::json::{self, Value};
use crate::prefab::terrainfootprint::Footprint;
use crate::unity::Vec3;

pub(crate) struct Library {
    prefabs: HashMap<String, Vec<Footprint>>,
}

impl Library {
    pub(crate) fn read(path: &Path) -> Result<Library, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let root = json::parse(&text).map_err(|e| format!("{}: {e}", path.display()))?;

        let mut prefabs: HashMap<String, Vec<Footprint>> = HashMap::new();
        for prefab in root.get("prefabs").map(Value::array).unwrap_or_default() {
            let name = prefab.get("name").and_then(Value::string).unwrap_or_default().to_string();
            let mut here = Vec::new();
            for entry in prefab.get("footprints").map(Value::array).unwrap_or_default() {
                let number = |key: &str, fallback: f32| {
                    entry.get(key).and_then(Value::f32).unwrap_or(fallback)
                };
                let ring: Vec<Vec3> = entry
                    .get("ring")
                    .map(Value::array)
                    .unwrap_or_default()
                    .iter()
                    .map(|v| fields::vec3(Some(v)))
                    .collect();
                let run_starts: Vec<i32> = entry
                    .get("runStarts")
                    .map(Value::array)
                    .unwrap_or_default()
                    .iter()
                    .filter_map(Value::f32)
                    .map(|f| f as i32)
                    .collect();
                let run_closed: Vec<bool> = entry
                    .get("runClosed")
                    .map(Value::array)
                    .unwrap_or_default()
                    .iter()
                    .map(|v| v.bool().unwrap_or(false))
                    .collect();
                // A run table longer than the ring can index it would panic in `GetRun`'s clamp
                // rather than here, where the file that caused it is still in hand.
                if !run_starts.is_empty() && run_closed.len() != run_starts.len() {
                    return Err(format!(
                        "{name}: {} runStarts but {} runClosed — GetRun reads them in step",
                        run_starts.len(),
                        run_closed.len()
                    ));
                }
                here.push(Footprint {
                    position: fields::vec3(entry.get("position")),
                    rotation: fields::rotation(entry.get("rotation")),
                    ring,
                    center: fields::vec3(entry.get("center")),
                    run_starts,
                    run_closed,
                    fill_offset: number("fillOffset", 0.0),
                    max_fill: number("maxFill", 4.0),
                    reject_above_gap: number("rejectAboveGap", 0.0),
                    rim_width: number("rimWidth", 2.0),
                    feather: number("feather", 3.0),
                    opacity: number("opacity", 1.0),
                    fill_interior: entry.get("fillInterior").and_then(Value::bool).unwrap_or(true),
                    max_tilt_degrees: number("maxTiltDegrees", 35.0),
                });
            }
            prefabs.insert(name.to_ascii_lowercase(), here);
        }
        Ok(Library { prefabs })
    }

    /// The footprint `Attribute.Find<TerrainFootprint>(ID)` would return, or `None`.
    pub(crate) fn find(&self, prefab: &str) -> Option<&Footprint> {
        self.prefabs.get(&prefab.to_ascii_lowercase())?.first()
    }

    pub(crate) fn prefabs(&self) -> usize {
        self.prefabs.len()
    }

    pub(crate) fn total(&self) -> usize {
        self.prefabs.values().map(Vec::len).sum()
    }
}

/// The library every placer needs, or the reason it cannot have one.
pub(crate) fn load(path: Option<&Path>) -> Result<Library, String> {
    let Some(path) = path else {
        return Err(
            "MAPX_FOOTPRINTS is unset. All five placers gate on CheckTerrainFootprint and fill the \
             height map under every accepted placement, so running without the library would \
             place against the wrong terrain — bake one with `prefabbake assetscenes.bundle \
             --write-footprints out.json`"
                .to_string(),
        );
    };
    Library::read(path)
}

#[cfg(test)]
mod tests;
