//! One entry of a `CustomMapSettings` monument list — the `Basic`, `Large` and `OilRig`
//! configuration schemas. Same rules as [`super::schema`]: every member, nothing else.

use crate::formats::json::Value;

use super::post::{Flatten, Thinning};
use super::read::{Obj, Parsed};
use super::schema::SELECTION;

const BIOMES: [&str; 5] = ["Snow", "Desert", "Forest", "Tundra", "Jungle"];
const TIERS: [&str; 3] = ["Tier0", "Tier1", "Tier2"];
const STRENGTH: [&str; 4] = ["Subtle", "Balanced", "Strong", "Max"];
const SCOPE: [&str; 3] = ["OutsideNoBuildZone", "FromMonument", "ThroughNoBuildZone"];
const ALIGNMENT: [&str; 4] = ["Top", "Left", "Right", "Bottom"];
const PLACEMENT_MODE: [&str; 3] = ["Anywhere", "Pinned", "Biome"];

/// `BasicMonumentConfiguration`, `LargeMonumentConfiguration` (adds `desired`) and
/// `OilRigConfiguration` (adds the three placement members).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Entry {
    Basic,
    Large,
    OilRig,
}

#[derive(Clone, Debug, Default)]
pub struct Monument {
    pub kind: Option<String>,
    pub blocked: bool,
    pub desired: bool,
    pub preferences: Vec<Preference>,
    pub distance_rules: Vec<DistanceRule>,
    pub nearby_prefab_rules: Vec<Thinning>,
    pub flatten: Option<Flatten>,
    pub amount: Option<i32>,
    pub spacing: Option<i32>,
    pub custom_prefab: Option<String>,
    pub biome_preference: bool,
    pub position: bool,
    /// `mode` of each oil rig placement.
    pub placements: Vec<String>,
}

/// One biome or tier preference; `selection` `null` reads as `NoPreference`.
#[derive(Clone, Debug, Default)]
pub struct Preference {
    /// Pointer to the preference object.
    pub at: String,
    pub tier: bool,
    /// `biomeType` or `tierType`, `None` when absent.
    pub kind: Option<String>,
    pub selection: String,
}

#[derive(Clone, Debug, Default)]
pub struct DistanceRule {
    pub at: String,
    pub target: Option<String>,
    pub min: Option<f64>,
    pub max: Option<f64>,
}

pub(super) fn parse(value: &Value, at: &str, entry: Entry) -> Parsed<Monument> {
    let mut members = vec![
        "type", "blocked", "allowedToSetBiomes", "biomePreferences", "allowedToSetTiers", "tierPreferences",
        "distanceRules", "nearbyPrefabRules", "flattenTerrain", "amount", "spacing", "customPrefab",
    ];
    if entry != Entry::Basic {
        members.push("desired");
    }
    if entry == Entry::OilRig {
        members.extend(["biomePreference", "position", "placements"]);
    }
    let o = Obj::new(value, at, &members)?;
    o.flag("allowedToSetBiomes")?;
    o.flag("allowedToSetTiers")?;
    let kind = o.choice("type", &super::prefabs::TYPES)?;
    let mut preferences = o.array("biomePreferences", |v, at| preference(v, at, false))?;
    preferences.extend(o.array("tierPreferences", |v, at| preference(v, at, true))?);
    let monument = kind.clone().unwrap_or_default();
    Ok(Monument {
        blocked: o.flag("blocked")?,
        desired: o.flag("desired")?,
        preferences,
        distance_rules: o.array("distanceRules", distance_rule)?,
        nearby_prefab_rules: o.array("nearbyPrefabRules", |v, at| super::post::thinning(v, at, &monument))?,
        flatten: o.object("flattenTerrain", |v, at| flatten(v, at, &monument))?.flatten(),
        amount: o.int("amount", 1, 15)?,
        spacing: o.int("spacing", 50, 500)?,
        custom_prefab: o
            .object("customPrefab", |v, at| {
                let c = Obj::new(v, at, &["enabled", "id"])?;
                let id = c.string("id")?;
                Ok(if c.flag("enabled")? { Some(id.unwrap_or_default()) } else { None })
            })?
            .flatten(),
        biome_preference: o
            .object("biomePreference", |v, at| {
                let b = Obj::new(v, at, &["enabled", "biome"])?;
                b.choice("biome", &BIOMES)?;
                b.flag("enabled")
            })?
            .unwrap_or(false),
        position: o
            .object("position", |v, at| {
                let p = Obj::new(v, at, &["enabled", "alignment", "position"])?;
                p.choice("alignment", &ALIGNMENT)?;
                p.number("position", 0.0, 1.0)?;
                p.flag("enabled")
            })?
            .unwrap_or(false),
        placements: o.array("placements", |v, at| {
            let p = Obj::new(v, at, &["mode", "alignment", "position", "biome"])?;
            p.choice("alignment", &ALIGNMENT)?;
            p.number("position", 0.0, 1.0)?;
            p.choice("biome", &BIOMES)?;
            Ok(p.choice("mode", &PLACEMENT_MODE)?.unwrap_or_else(|| "Anywhere".to_string()))
        })?,
        kind,
    })
}

fn preference(value: &Value, at: &str, tier: bool) -> Parsed<Preference> {
    let (key, kinds): (&str, &[&str]) = if tier { ("tierType", &TIERS) } else { ("biomeType", &BIOMES) };
    let o = Obj::new(value, at, &[key, "selection"])?;
    Ok(Preference {
        at: at.to_string(),
        tier,
        kind: o.choice(key, kinds)?,
        selection: o.choice("selection", &SELECTION)?.unwrap_or_else(|| "NoPreference".to_string()),
    })
}

pub(super) fn distance_rule(value: &Value, at: &str) -> Parsed<DistanceRule> {
    let o = Obj::new(value, at, &["target", "minDistance", "maxDistance"])?;
    Ok(DistanceRule {
        at: at.to_string(),
        target: o.string("target")?,
        min: o.number("minDistance", 0.0, f64::MAX)?,
        max: o.number("maxDistance", 0.0, f64::MAX)?,
    })
}

/// `None` while disabled. The schema's `null` defaults are filled in: 120 m, `Balanced`,
/// `OutsideNoBuildZone`.
fn flatten(value: &Value, at: &str, monument: &str) -> Parsed<Option<Flatten>> {
    let o = Obj::new(value, at, &["enabled", "distance", "strength", "scope"])?;
    let distance = o.number("distance", 30.0, 600.0)?.unwrap_or(120.0) as f32;
    let strength = o.choice("strength", &STRENGTH)?.unwrap_or_else(|| "Balanced".to_string());
    let scope = o.choice("scope", &SCOPE)?.unwrap_or_else(|| "OutsideNoBuildZone".to_string());
    Ok(o.flag("enabled")?.then(|| Flatten { monument: monument.to_string(), distance, strength, scope }))
}
