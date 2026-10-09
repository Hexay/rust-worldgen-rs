//! Where a `TerrainPlacement`'s eight `Texture2DRef` slots get their pixels.
//!
//! The accessors themselves are **not** here. [`crate::formats::bake::placements::Map`] is `TextureData`, and a
//! second transcription of `GetInterpolatedHalf` next to it is how two subtly different answers
//! enter a codebase — so this is only the lookup: guid in, loaded map out, plus the check that the
//! map was baked through the accessor the consumer is about to read it with.
//!
//! The producer and the port meet at the artefact and nowhere else (docs/guides/PLACEMENT-BAKE.md), so finding
//! it is a path rule rather than a build dependency: `MAPX_PLACEMENTS` names one outright,
//! `MAPX_MONUMENTS_BUNDLE` names the bundle to key one from, and the binaries default that to the
//! dedicated server's own `monuments.bundle` (`cli/env.rs`), where a bake for this machine belongs.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::formats::bake::placements::{self, Kind, Map};

/// Which `TextureData` accessor a slot is read through, and therefore what the bake stored.
/// A mismatch is an error rather than a reinterpretation: `Map::colour` reconstructs the dropped
/// channels from the kind, so reading a `Vector` map as a `Short` silently yields wrong heights.
pub(crate) fn kind_for(slot: &str) -> Kind {
    match slot {
        "heightmap" | "watermap" => Kind::Short,
        "topologymap" => Kind::Int,
        "alphamap" | "blendmap" => Kind::Alpha,
        _ => Kind::Vector,
    }
}

/// The maps one stage needs, loaded once and held — a stamp paints millions of texels out of a
/// handful of maps, and the biggest is 2049x2049.
#[derive(Default)]
pub(crate) struct Textures {
    maps: HashMap<String, Map>,
}

impl Textures {
    /// Loads `wanted`, a list of `(slot, guid)` as [`super::TerrainPlacement::required_guids`]
    /// produces it. A guid absent from the artefact is an error naming it, not a skipped map.
    ///
    /// Each map is read, LZ4-decoded and checksummed on its own thread — they are independent and
    /// `Bake::load` opens its own handle — and the first error in `wanted` order is the one returned.
    pub(crate) fn load(artefact: &Path, wanted: &[(&str, &str)]) -> Result<Textures, String> {
        let bake = placements::Bake::open(artefact)?;
        let mut unique: Vec<(&str, &str)> = Vec::new();
        for &(slot, guid) in wanted {
            if !unique.iter().any(|(_, seen)| *seen == guid) {
                unique.push((slot, guid));
            }
        }
        let loaded: Vec<Result<Map, String>> = std::thread::scope(|s| {
            let handles: Vec<_> = unique.iter().map(|(_, guid)| s.spawn(|| bake.load(guid))).collect();
            handles.into_iter().map(|h| h.join().expect("a texture load panicked")).collect()
        });
        let mut maps = HashMap::new();
        for ((slot, guid), map) in unique.into_iter().zip(loaded) {
            let map = map?;
            let want = kind_for(slot);
            if map.kind != want {
                return Err(format!(
                    "{slot} {guid} was baked as {:?}, but {slot} is read as {want:?}",
                    map.kind
                ));
            }
            maps.insert(guid.to_string(), map);
        }
        Ok(Textures { maps })
    }

    #[cfg(test)]
    pub(crate) fn insert(&mut self, guid: &str, map: Map) {
        self.maps.insert(guid.to_string(), map);
    }

    pub(crate) fn get(&self, guid: &str) -> Option<&Map> {
        self.maps.get(guid)
    }
}

/// Where this machine's bake lives, whether or not it has been built yet.
pub(crate) fn artefact(bakes: &crate::runtime::inputs::Bakes) -> Result<PathBuf, String> {
    if let Some(path) = &bakes.placements {
        return Ok(path.clone());
    }
    let bundle = bakes
        .monuments_bundle
        .as_deref()
        .ok_or("no placement bake: set MAPX_PLACEMENTS or MAPX_MONUMENTS_BUNDLE")?;
    placements::cache_path(&[bundle])
}
