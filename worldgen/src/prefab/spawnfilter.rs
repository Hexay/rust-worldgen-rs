//! `SpawnFilter` — the accept/weight test every placement stage runs on a candidate position.
//!
//! Shared rather than monument-specific: `PlaceMonuments`, the decor and cliff stages and several
//! layout stages all carry one of these and all call `GetFactor`. Its masks come from the scene, so
//! a stage supplies them from its dumped fields.

use crate::formats::json::Value;
use crate::terrain::sample::Sampler;

/// `-1` is "any", which is the serialised default for the three inclusive masks.
pub(crate) const ANY: i32 = -1;

#[derive(Clone, Copy, Debug)]
pub struct SpawnFilter {
    pub(crate) splat_type: i32,
    pub(crate) biome_type: i32,
    pub(crate) topology_any: i32,
    pub(crate) topology_all: i32,
    pub(crate) topology_not: i32,
}

impl Default for SpawnFilter {
    fn default() -> Self {
        SpawnFilter { splat_type: ANY, biome_type: ANY, topology_any: ANY, topology_all: 0, topology_not: 0 }
    }
}

impl SpawnFilter {
    /// `GetFactor(normX, normZ, checkPlacementMap, checkTopologyRadius)`.
    ///
    /// Returns a *weight*, not a verdict: the splat branch returns the splat coverage, which
    /// `PlaceMonuments` then squares and compares against a random roll. Every other branch is a
    /// hard reject (0) or a pass (1).
    pub(crate) fn factor(
        &self,
        sampler: &Sampler,
        norm_x: f32,
        norm_z: f32,
        check_placement: bool,
        topology_radius: f32,
    ) -> f32 {
        if check_placement && sampler.get_blocked_norm(norm_x, norm_z) {
            return 0.0;
        }

        // An empty TopologyAny only logs an error in the game and falls through, so it must not be
        // treated as a reject here.
        if self.topology_any != 0
            && (self.topology_any != ANY || self.topology_all != 0 || self.topology_not != 0)
        {
            // Only `topology_not` reads the mask for presence; the other two ask whether a bit is
            // absent from the WHOLE disc, which no prefix can answer. So hand the scan a stop mask
            // exactly when both of those tests are inert, and take the full walk otherwise.
            let stop = if self.topology_any == ANY && self.topology_all == 0 {
                self.topology_not
            } else {
                0
            };
            let topology = if topology_radius > 0.0 {
                sampler.get_topology_radius_norm_until(norm_x, norm_z, topology_radius, stop)
            } else {
                sampler.get_topology_norm(norm_x, norm_z)
            };
            if self.topology_any != ANY && topology & self.topology_any == 0 {
                return 0.0;
            }
            if self.topology_not != 0 && topology & self.topology_not != 0 {
                return 0.0;
            }
            if self.topology_all != 0 && topology & self.topology_all != self.topology_all {
                return 0.0;
            }
        }

        if self.biome_type != 0
            && self.biome_type != ANY
            && sampler.get_biome_max_type_norm(norm_x, norm_z) & self.biome_type == 0
        {
            return 0.0;
        }

        if self.splat_type != 0 && self.splat_type != ANY {
            return sampler.get_splat_norm(norm_x, norm_z, self.splat_type);
        }
        1.0
    }
}

/// The serialised `SpawnFilter` object, wherever it hangs — a stage's `fields.Filter` or a
/// `TerrainFilter`'s `Filter`. `None` yields [`SpawnFilter::default`], which is what a filter with
/// every mask left at its serialised default means.
pub fn read(filter: Option<&Value>) -> Result<SpawnFilter, String> {
    let field = |name: &str, table: &[(&str, i32)], fallback: i32| -> Result<i32, String> {
        match filter.and_then(|f| f.get(name)).and_then(Value::string) {
            None => Ok(fallback),
            Some(text) => crate::terrain::flags::parse(text, table),
        }
    };
    Ok(SpawnFilter {
        // `public TerrainSplat.Enum SplatType` — the probe writes it numerically on most prefabs but
        // by name where the mask is a single flag (`decor/v3_ice_sheets` filters say "Snow"), so the
        // table has to be here; an empty one makes every named mask a hard load error.
        splat_type: field("SplatType", &crate::terrain::flags::SPLATS, ANY)?,
        biome_type: field("BiomeType", &crate::terrain::flags::BIOMES, ANY)?,
        topology_any: field("TopologyAny", &crate::terrain::flags::TOPOLOGIES, ANY)?,
        topology_all: field("TopologyAll", &crate::terrain::flags::TOPOLOGIES, 0)?,
        topology_not: field("TopologyNot", &crate::terrain::flags::TOPOLOGIES, 0)?,
    })
}
