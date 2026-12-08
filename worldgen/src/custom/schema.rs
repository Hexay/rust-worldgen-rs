//! RustMaps v4 `CustomMapSettings`, read verbatim: every member, every enum, and nothing else —
//! an unknown member or an out-of-range value is an error, never skipped. The schema is
//! `rustmaps_v4_swagger.json` (see docs/guides/CUSTOM-GENERATOR.md); field meaning is the
//! translator's business, not this file's. Monument list entries are [`super::monument`].

use crate::formats::json::Value;

use super::monument::{self, Entry, Monument};
use super::read::{Obj, Parsed};

pub const SELECTION: [&str; 3] = ["Wanted", "NotWanted", "NoPreference"];
pub const RESOLUTION: [&str; 4] = ["Full", "Half", "Quarter", "Eighth"];
const BIOME_ANGLE: [&str; 5] = ["TopSnowBottomDesert", "LeftDesertRightSnow", "TopDesertBottomSnow", "LeftSnowRightDesert", "Default"];
const LOOT_ANGLE: [&str; 5] = ["TopTier2BottomTier0", "LeftTier2RightTier0", "TopTier0BottomTier2", "LeftTier0RightTier2", "Default"];

/// The twelve monument lists, in schema order, and which entry schema each takes.
pub const GROUPS: [(&str, Entry); 12] = [
    ("oilRigConfigurations", Entry::OilRig),
    ("safezones", Entry::Large),
    ("largeMonuments", Entry::Large),
    ("smallMonuments", Entry::Basic),
    ("harbors", Entry::Basic),
    ("waterWells", Entry::Basic),
    ("caves", Entry::Basic),
    ("mountains", Entry::Basic),
    ("quarries", Entry::Basic),
    ("icebergs", Entry::Basic),
    ("iceLakes", Entry::Basic),
    ("ruins", Entry::Basic),
];

const TOP: [&str; 37] = [
    "version", "generateRingRoad", "generateAboveGroundTrainTracks", "removeSmallPowerLines",
    "removeLargePowerLines", "removeCarWrecks", "removeRivers", "riverCount", "riverWidth",
    "riverMaxLength", "allowBuildingOnRoads", "modifyTiers", "trySpawningOutpostInCenter",
    "terrainConfiguration", "oilRigConfigurations", "safezones", "largeMonuments", "smallMonuments",
    "harbors", "waterWells", "caves", "mountains", "quarries", "icebergs", "iceLakes", "ruins",
    "fileName", "webhook", "underwaterLabsConfiguration", "lakesConfiguration", "oasesConfiguration",
    "canyonsConfiguration", "blockedPrefabs", "removeUndergroundTunnels", "embedCargoShipPath",
    "heightmapResolution", "splatmapResolution",
];

#[derive(Clone, Debug, Default)]
pub struct CustomMapSettings {
    pub generate_ring_road: Option<String>,
    pub generate_above_ground_train_tracks: Option<String>,
    pub remove_small_power_lines: bool,
    pub remove_large_power_lines: bool,
    pub remove_car_wrecks: bool,
    pub remove_rivers: bool,
    pub river_count: Option<i32>,
    pub river_width: Option<f64>,
    pub river_max_length: Option<f64>,
    pub allow_building_on_roads: bool,
    pub modify_tiers: bool,
    pub try_spawning_outpost_in_center: bool,
    pub terrain: Option<Terrain>,
    /// One list per [`GROUPS`] entry, in that order.
    pub monuments: Vec<Vec<Monument>>,
    pub file_name: bool,
    pub webhook: Option<Toggle>,
    pub underwater_labs: Option<Lab>,
    pub lakes: Option<Lab>,
    pub oases: Option<Lab>,
    pub canyons: Option<Lab>,
    /// The bare-string form reads as a name with no `percent` and no `children`.
    pub blocked_prefabs: Vec<super::post::BlockedPrefab>,
    pub remove_underground_tunnels: bool,
    pub embed_cargo_ship_path: bool,
    pub heightmap_resolution: Option<String>,
    pub splatmap_resolution: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Terrain {
    pub island: Option<Toggle>,
    pub reduce_mountains: bool,
    pub tiers: Option<Weights>,
    pub biomes: Option<Weights>,
    pub jungle: Option<f64>,
    pub match_biome_percentages: bool,
    pub flatten_shore_and_bay: bool,
    pub biome_axis_angle: Option<String>,
    pub loot_axis_angle: Option<String>,
}

/// A section with an `enabled` switch; the rest of it matters only while that is on.
#[derive(Clone, Debug, Default)]
pub struct Toggle {
    pub enabled: bool,
}

/// `tierConfig` (three weights) or `biomeConfig` (four), present only while enabled. A missing
/// weight is 0, per the schema.
#[derive(Clone, Debug, Default)]
pub struct Weights {
    pub weights: Vec<f64>,
}

#[derive(Clone, Debug, Default)]
pub struct Lab {
    pub blocked: bool,
    pub generate: Option<String>,
    pub min_amount: Option<i32>,
    pub max_amount: Option<i32>,
    pub distance_rules: Vec<monument::DistanceRule>,
}

pub fn parse(value: &Value) -> Parsed<CustomMapSettings> {
    let o = Obj::new(value, "", &TOP)?;
    o.int("version", i32::MIN, i32::MAX)?;
    let lab = |key: &str, labs: bool| o.object(key, |v, at| parse_lab(v, at, labs));
    Ok(CustomMapSettings {
        generate_ring_road: o.choice("generateRingRoad", &SELECTION)?,
        generate_above_ground_train_tracks: o.choice("generateAboveGroundTrainTracks", &SELECTION)?,
        remove_small_power_lines: o.flag("removeSmallPowerLines")?,
        remove_large_power_lines: o.flag("removeLargePowerLines")?,
        remove_car_wrecks: o.flag("removeCarWrecks")?,
        remove_rivers: o.flag("removeRivers")?,
        river_count: o.int("riverCount", 0, 8)?,
        river_width: o.number("riverWidth", 2.0, 20.0)?,
        river_max_length: o.number("riverMaxLength", 800.0, 3000.0)?,
        allow_building_on_roads: o.flag("allowBuildingOnRoads")?,
        modify_tiers: o.flag("modifyTiers")?,
        try_spawning_outpost_in_center: o.flag("trySpawningOutpostInCenter")?,
        terrain: o.object("terrainConfiguration", parse_terrain)?,
        monuments: GROUPS
            .iter()
            .map(|(key, entry)| o.array(key, |v, at| monument::parse(v, at, *entry)))
            .collect::<Parsed<_>>()?,
        file_name: o.raw("fileName").is_some(),
        webhook: o.object("webhook", |v, at| toggle(v, at, &["enabled", "url"]))?,
        underwater_labs: lab("underwaterLabsConfiguration", true)?,
        lakes: lab("lakesConfiguration", false)?,
        oases: lab("oasesConfiguration", false)?,
        canyons: lab("canyonsConfiguration", false)?,
        blocked_prefabs: o.array("blockedPrefabs", parse_blocked)?,
        remove_underground_tunnels: o.flag("removeUndergroundTunnels")?,
        embed_cargo_ship_path: o.flag("embedCargoShipPath")?,
        heightmap_resolution: o.choice("heightmapResolution", &RESOLUTION)?,
        splatmap_resolution: o.choice("splatmapResolution", &RESOLUTION)?,
    })
}

fn toggle(value: &Value, at: &str, members: &[&str]) -> Parsed<Toggle> {
    Ok(Toggle { enabled: Obj::new(value, at, members)?.flag("enabled")? })
}

fn parse_terrain(value: &Value, at: &str) -> Parsed<Terrain> {
    const MEMBERS: [&str; 7] =
        ["islandConfig", "mountainConfig", "tierConfig", "biomeConfig", "flattenShoreAndBay", "biomeAxisAngle", "lootAxisAngle"];
    let o = Obj::new(value, at, &MEMBERS)?;
    let island = o.object("islandConfig", |v, at| {
        let island = Obj::new(v, at, &["enabled", "intensity"])?;
        island.int("intensity", 0, 10)?;
        Ok(Toggle { enabled: island.flag("enabled")? })
    })?;
    let reduce_mountains = o
        .object("mountainConfig", |v, at| Obj::new(v, at, &["reduceMountains"])?.flag("reduceMountains"))?
        .unwrap_or(false);
    let tiers = o.object("tierConfig", |v, at| weights(v, at, &TIER_KEYS, &[]))?;
    let biome = o.object("biomeConfig", |v, at| {
        let section = weights(v, at, &BIOME_KEYS, &BIOME_EXTRA)?;
        let b = Obj::new(v, at, &section_members(&BIOME_KEYS, &BIOME_EXTRA))?;
        Ok((section, b.number("junglePercentage", 0.0, 1.0)?, b.flag("matchBiomePercentages")?))
    })?;
    let (biomes, jungle, match_biome_percentages) = match biome {
        Some((Some(weights), jungle, matching)) => (Some(weights), jungle, matching),
        _ => (None, None, false),
    };
    Ok(Terrain {
        island,
        reduce_mountains,
        tiers: tiers.flatten(),
        biomes,
        jungle,
        match_biome_percentages,
        flatten_shore_and_bay: o.flag("flattenShoreAndBay")?,
        biome_axis_angle: o.choice("biomeAxisAngle", &BIOME_ANGLE)?,
        loot_axis_angle: o.choice("lootAxisAngle", &LOOT_ANGLE)?,
    })
}

const TIER_KEYS: [&str; 3] = ["tier0Percentage", "tier1Percentage", "tier2Percentage"];
const BIOME_KEYS: [&str; 4] = ["aridPercentage", "temperatePercentage", "tundraPercentage", "arcticPercentage"];
const BIOME_EXTRA: [&str; 2] = ["junglePercentage", "matchBiomePercentages"];

fn section_members<'a>(keys: &[&'a str], extra: &[&'a str]) -> Vec<&'a str> {
    ["enabled"].iter().chain(keys).chain(extra).copied().collect()
}

/// `None` while the section is disabled: its values are then inert, so only their types are checked.
fn weights(value: &Value, at: &str, keys: &[&str], extra: &[&str]) -> Parsed<Option<Weights>> {
    let o = Obj::new(value, at, &section_members(keys, extra))?;
    let weights = keys.iter().map(|key| Ok(o.number(key, 0.0, 1.0)?.unwrap_or(0.0))).collect::<Parsed<Vec<f64>>>()?;
    if !o.flag("enabled")? {
        return Ok(None);
    }
    if weights.iter().all(|w| *w == 0.0) {
        return Err(super::read::invalid(at, "needs at least one weight above 0"));
    }
    Ok(Some(Weights { weights }))
}

fn parse_lab(value: &Value, at: &str, labs: bool) -> Parsed<Lab> {
    let mut members = vec!["minAmount", "maxAmount", "blocked", "generate"];
    if labs {
        members.push("distanceRules");
    }
    let o = Obj::new(value, at, &members)?;
    Ok(Lab {
        blocked: o.flag("blocked")?,
        generate: o.choice("generate", &SELECTION)?,
        min_amount: o.int("minAmount", 0, 20)?,
        max_amount: o.int("maxAmount", 0, 20)?,
        distance_rules: o.array("distanceRules", monument::distance_rule)?,
    })
}

/// An empty name would be a substring of every prefab, so it is refused rather than blocking all.
fn parse_blocked(value: &Value, at: &str) -> Parsed<super::post::BlockedPrefab> {
    let entry = match value.string() {
        Some(name) => super::post::BlockedPrefab { name: name.to_string(), ..Default::default() },
        None => {
            let o = Obj::new(value, at, &["name", "percent", "children"])?;
            super::post::BlockedPrefab {
                name: o.required_string("name")?,
                percent: o.int("percent", 0, 100)?,
                children: o.array("children", super::post::piece)?,
            }
        }
    };
    if entry.name.is_empty() {
        return Err(super::read::invalid(at, "needs a non-empty prefab name"));
    }
    Ok(entry)
}
