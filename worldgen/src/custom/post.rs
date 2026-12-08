//! Class C settings: no game equivalent, so they are applied to the finished world rather than
//! inside a stage. Plain data — the translator fills it, `worldgen/src/postprocess/` consumes it.
//! Until a kind is flagged in [`IMPLEMENTED`] the validator rejects it, so nothing here is ever
//! silently dropped.

use crate::formats::json::Value;

use super::read::{Obj, Parsed};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PostOps {
    /// `flattenTerrain` on a monument entry, while `enabled`.
    pub flatten: Vec<Flatten>,
    /// `nearbyPrefabRules` on a monument entry.
    pub thinning: Vec<Thinning>,
    /// `blockedPrefabs` entries with a `percent` or `children` — the plain form is the game
    /// blacklist, see `translate`.
    pub blocklist: Vec<BlockedPrefab>,
    /// `customPrefab` on a monument entry, while `enabled`.
    pub custom_prefabs: Vec<CustomPrefabSwap>,
    pub heightmap_resolution: Resolution,
    pub splatmap_resolution: Resolution,
}

impl PostOps {
    pub fn is_empty(&self) -> bool {
        *self == PostOps::default()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Flatten {
    /// The RustMaps monument type, e.g. "Launch Site".
    pub monument: String,
    /// Metres; the schema's `null` default of 120 is filled in.
    pub distance: f32,
    /// `Subtle` | `Balanced` | `Strong` | `Max`.
    pub strength: String,
    /// `OutsideNoBuildZone` | `FromMonument` | `ThroughNoBuildZone`.
    pub scope: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Thinning {
    pub monument: String,
    /// Case-insensitive substring of the prefab path.
    pub name: String,
    /// Share to remove; `None` removes all, `Some(0)` only `children`.
    pub percent: Option<i32>,
    pub distance: f32,
    pub children: Vec<Piece>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct BlockedPrefab {
    pub name: String,
    pub percent: Option<i32>,
    pub children: Vec<Piece>,
}

/// A piece inside a prefab, matched whole and case-insensitively.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Piece {
    pub name: String,
    pub percent: Option<i32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CustomPrefabSwap {
    pub monument: String,
    pub id: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Resolution {
    #[default]
    Full,
    Half,
    Quarter,
    Eighth,
}

impl Resolution {
    pub fn parse(name: &str) -> Option<Resolution> {
        match name {
            "Full" => Some(Resolution::Full),
            "Half" => Some(Resolution::Half),
            "Quarter" => Some(Resolution::Quarter),
            "Eighth" => Some(Resolution::Eighth),
            _ => None,
        }
    }

    /// The per-axis downsample factor.
    pub fn divisor(self) -> u32 {
        match self {
            Resolution::Full => 1,
            Resolution::Half => 2,
            Resolution::Quarter => 4,
            Resolution::Eighth => 8,
        }
    }
}

/// Which kinds `postprocess` applies. Flip one only together with its implementation.
pub struct Support {
    pub flatten: bool,
    pub thinning: bool,
    pub blocklist: bool,
    pub custom_prefabs: bool,
    pub resolution: bool,
}

/// Each kind's sub-options are still judged one by one, in `adapt`.
pub const IMPLEMENTED: Support =
    Support { flatten: true, thinning: true, blocklist: true, custom_prefabs: true, resolution: true };

pub(super) fn thinning(value: &Value, at: &str, monument: &str) -> Parsed<Thinning> {
    let o = Obj::new(value, at, &["name", "percent", "distance", "children"])?;
    Ok(Thinning {
        monument: monument.to_string(),
        name: o.required_string("name")?,
        percent: o.int("percent", 0, 100)?,
        distance: o.number("distance", 0.0, f64::MAX)?.ok_or_else(|| super::read::invalid(&o.at("distance"), "is required"))? as f32,
        children: o.array("children", piece)?,
    })
}

pub(super) fn piece(value: &Value, at: &str) -> Parsed<Piece> {
    if let Some(name) = value.string() {
        return Ok(Piece { name: name.to_string(), percent: None });
    }
    let o = Obj::new(value, at, &["name", "percent"])?;
    Ok(Piece { name: o.required_string("name")?, percent: o.int("percent", 1, 100)? })
}
