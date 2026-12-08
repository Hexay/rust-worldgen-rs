//! The typed parameters of each post-op. Built by [`super::parse`] from a JSON file, or directly by
//! a caller that already holds a validated config (the RustMaps translator).

use std::path::PathBuf;

/// `customPrefab.margin` when unset, in metres.
pub const CUSTOM_DEFAULT_MARGIN: f32 = 50.0;

/// Every op is optional; `PostOps::default()` changes nothing.
#[derive(Clone, Debug, Default)]
pub struct PostOps {
    /// Seeds every percent selection, so the same ops on the same map remove the same prefabs.
    pub seed: u32,
    pub remove: Vec<Remove>,
    pub thin: Vec<Thin>,
    pub custom: Vec<CustomPrefab>,
    pub flatten: Vec<Flatten>,
    pub heightmap: Resolution,
    pub splatmap: Resolution,
}

impl PostOps {
    pub fn is_noop(&self) -> bool {
        self.remove.is_empty()
            && self.thin.is_empty()
            && self.custom.is_empty()
            && self.flatten.is_empty()
            && self.heightmap == Resolution::Full
            && self.splatmap == Resolution::Full
    }

    /// Whether any op matches prefabs by name (the resolution ops do not).
    pub fn needs_catalog(&self) -> bool {
        !(self.remove.is_empty() && self.thin.is_empty() && self.custom.is_empty() && self.flatten.is_empty())
    }
}

/// `blockedPrefabs` `{name, percent}`: delete a share of every prefab whose path contains `name`.
#[derive(Clone, Debug)]
pub struct Remove {
    /// Lowercase substring of the prefab path.
    pub name: String,
    /// 1..=100.
    pub percent: u8,
}

/// `nearbyPrefabRules`: delete a share of the `name` matches within `distance` of each `around`
/// monument's footprint.
#[derive(Clone, Debug)]
pub struct Thin {
    /// Lowercase substring of the anchor monument's prefab path.
    pub around: String,
    pub name: String,
    pub percent: u8,
    pub distance: f32,
}

/// `customPrefab`: re-place each `target` monument as the monument plus the prefabs around it in a
/// RustEdit `.map` that contains the stock monument — see [`super::custom`].
#[derive(Clone, Debug)]
pub struct CustomPrefab {
    pub target: String,
    pub map: PathBuf,
    /// How far from the anchor's footprint a prefab in `map` still belongs to the custom prefab.
    pub margin: f32,
}

/// `flattenTerrain` — see [`super::flatten`].
#[derive(Clone, Debug)]
pub struct Flatten {
    pub target: String,
    pub distance: f32,
    pub strength: Strength,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Strength {
    Subtle,
    Balanced,
    Strong,
    Max,
}

impl Strength {
    /// The share of the gap to the pad height closed in the flattening core.
    pub fn factor(self) -> f32 {
        match self {
            Strength::Subtle => 0.25,
            Strength::Balanced => 0.5,
            Strength::Strong => 0.75,
            Strength::Max => 1.0,
        }
    }

    pub fn parse(name: &str) -> Option<Strength> {
        Some(match name {
            "Subtle" => Strength::Subtle,
            "Balanced" => Strength::Balanced,
            "Strong" => Strength::Strong,
            "Max" => Strength::Max,
            _ => return None,
        })
    }
}

/// `LayerResolution`: per-axis downsample factor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Resolution {
    #[default]
    Full,
    Half,
    Quarter,
    Eighth,
}

impl Resolution {
    pub fn factor(self) -> usize {
        match self {
            Resolution::Full => 1,
            Resolution::Half => 2,
            Resolution::Quarter => 4,
            Resolution::Eighth => 8,
        }
    }

    pub fn parse(name: &str) -> Option<Resolution> {
        Some(match name {
            "Full" => Resolution::Full,
            "Half" => Resolution::Half,
            "Quarter" => Resolution::Quarter,
            "Eighth" => Resolution::Eighth,
            _ => return None,
        })
    }
}
