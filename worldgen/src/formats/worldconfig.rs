//! `WorldConfig` as JSON: the game's own `world.configfile` format, and the `config` member every
//! capture's `world.json` records.
//!
//! Newtonsoft matches member names case-insensitively and fills omitted members from a fresh
//! `WorldConfig`; both are kept. Where it would coerce or skip — a string for a number, `null` for a
//! scalar, an unknown member — this refuses instead, because a setting the port drops is a map the
//! game would not make.

use std::path::Path;

use crate::formats::json::{self, object, Value};
use crate::runtime::config::WorldConfig;

/// The members as the game spells them; `JsonString` is the loader's echo of its input and sets
/// nothing.
const MEMBERS: [&str; 19] = [
    "JsonString",
    "PercentageTier0",
    "PercentageTier1",
    "PercentageTier2",
    "PercentageBiomeArid",
    "PercentageBiomeTemperate",
    "PercentageBiomeTundra",
    "PercentageBiomeArctic",
    "PercentageBiomeJungle",
    "MainRoads",
    "SideRoads",
    "Trails",
    "Rivers",
    "Powerlines",
    "AboveGroundRails",
    "BelowGroundRails",
    "UnderwaterLabs",
    "PrefabBlacklist",
    "PrefabWhitelist",
];

/// A `world.configfile` as written, before `LoadFromWorldConfig` — call [`WorldConfig::loaded`] for
/// what the game runs with.
pub fn parse(text: &str) -> Result<WorldConfig, String> {
    from_value(&json::parse(text)?)
}

/// What `World.Config` held when the capture was taken — already loaded, so not renormalised again.
/// Absent `config` is a server started without a config file, which is the vanilla default; so is
/// a directory with no `world.json`, which no stage could read a seed from either.
pub fn recorded(trace: &Path) -> Result<WorldConfig, String> {
    if !trace.join("world.json").is_file() {
        return Ok(WorldConfig::default());
    }
    let head = crate::formats::runstate::world_head(trace)?;
    match head.get("config") {
        None | Some(Value::Null) => Ok(WorldConfig::default()),
        Some(config) => from_value(config).map_err(|e| format!("{}: config: {e}", trace.join("world.json").display())),
    }
}

pub fn from_value(value: &Value) -> Result<WorldConfig, String> {
    let Value::Object(map) = value else {
        return Err("a WorldConfig must be a JSON object".to_string());
    };
    let mut config = WorldConfig::default();
    for (key, value) in map {
        let member = MEMBERS
            .iter()
            .find(|m| m.eq_ignore_ascii_case(key))
            .ok_or_else(|| format!("unknown WorldConfig member {key:?}"))?;
        set(&mut config, member, value).map_err(|e| format!("{member}: {e}"))?;
    }
    Ok(config)
}

fn set(config: &mut WorldConfig, member: &str, value: &Value) -> Result<(), String> {
    let number = || value.number().map(|n| n as f32).ok_or("want a number");
    let flag = || value.bool().ok_or("want true or false");
    match member {
        "JsonString" => {
            value.string().ok_or("want a string")?;
        }
        "PercentageTier0" => config.tier0 = number()?,
        "PercentageTier1" => config.tier1 = number()?,
        "PercentageTier2" => config.tier2 = number()?,
        "PercentageBiomeArid" => config.biome_arid = number()?,
        "PercentageBiomeTemperate" => config.biome_temperate = number()?,
        "PercentageBiomeTundra" => config.biome_tundra = number()?,
        "PercentageBiomeArctic" => config.biome_arctic = number()?,
        "PercentageBiomeJungle" => config.biome_jungle = number()?,
        "MainRoads" => config.main_roads = flag()?,
        "SideRoads" => config.side_roads = flag()?,
        "Trails" => config.trails = flag()?,
        "Rivers" => config.rivers = flag()?,
        "Powerlines" => config.powerlines = flag()?,
        "AboveGroundRails" => config.above_ground_rails = flag()?,
        "BelowGroundRails" => config.below_ground_rails = flag()?,
        "UnderwaterLabs" => config.underwater_labs = flag()?,
        "PrefabBlacklist" => config.prefab_blacklist = strings(value)?,
        "PrefabWhitelist" => config.prefab_whitelist = strings(value)?,
        _ => unreachable!("every MEMBERS entry has an arm"),
    }
    Ok(())
}

/// `LoadFromWorldConfig` reads a `null` list as empty.
fn strings(value: &Value) -> Result<Vec<String>, String> {
    match value {
        Value::Null => Ok(Vec::new()),
        Value::Array(items) => items
            .iter()
            .map(|item| item.string().map(str::to_string).ok_or_else(|| "want an array of strings".to_string()))
            .collect(),
        _ => Err("want an array of strings".to_string()),
    }
}

/// The game's spelling. Each weight is written as the `f64` of its `f32`, which parses back —
/// through `double`, then `float`, as Newtonsoft does — to the same bits.
pub fn to_value(config: &WorldConfig) -> Value {
    let number = |x: f32| Value::Number(x as f64);
    let list = |items: &[String]| Value::Array(items.iter().cloned().map(Value::String).collect());
    object([
        ("PercentageTier0", number(config.tier0)),
        ("PercentageTier1", number(config.tier1)),
        ("PercentageTier2", number(config.tier2)),
        ("PercentageBiomeArid", number(config.biome_arid)),
        ("PercentageBiomeTemperate", number(config.biome_temperate)),
        ("PercentageBiomeTundra", number(config.biome_tundra)),
        ("PercentageBiomeArctic", number(config.biome_arctic)),
        ("PercentageBiomeJungle", number(config.biome_jungle)),
        ("MainRoads", Value::Bool(config.main_roads)),
        ("SideRoads", Value::Bool(config.side_roads)),
        ("Trails", Value::Bool(config.trails)),
        ("Rivers", Value::Bool(config.rivers)),
        ("Powerlines", Value::Bool(config.powerlines)),
        ("AboveGroundRails", Value::Bool(config.above_ground_rails)),
        ("BelowGroundRails", Value::Bool(config.below_ground_rails)),
        ("UnderwaterLabs", Value::Bool(config.underwater_labs)),
        ("PrefabBlacklist", list(&config.prefab_blacklist)),
        ("PrefabWhitelist", list(&config.prefab_whitelist)),
    ])
}

#[cfg(test)]
mod tests {
    use super::{parse, to_value};
    use crate::formats::json;
    use crate::runtime::config::WorldConfig;

    #[test]
    fn omitted_members_keep_class_defaults_and_names_ignore_case() {
        let config = parse(r#"{"rivers": false, "PERCENTAGETIER0": 1, "PrefabBlacklist": ["decor/iceberg/"]}"#).unwrap();
        assert!(!config.rivers);
        assert_eq!(config.tier0, 1.0);
        assert_eq!(config.tier1, 0.3);
        assert_eq!(config.prefab_blacklist, ["decor/iceberg/"]);
        assert!(config.main_roads);
    }

    #[test]
    fn what_newtonsoft_would_coerce_or_skip_is_refused() {
        assert!(parse(r#"{"Rivers": "false"}"#).is_err());
        assert!(parse(r#"{"PercentageTier0": null}"#).is_err());
        assert!(parse(r#"{"Volcanoes": true}"#).is_err());
        assert!(parse(r#"[]"#).is_err());
        assert_eq!(parse(r#"{"PrefabWhitelist": null}"#).unwrap().prefab_whitelist, Vec::<String>::new());
    }

    #[test]
    fn written_weights_parse_back_to_the_same_bits() {
        let config = WorldConfig { tier0: 0.1, biome_jungle: 0.123_456_79, ..WorldConfig::default() }.loaded();
        let back = parse(&to_value(&config).to_json()).unwrap();
        assert_eq!(back, config);
        assert_eq!(json::parse(&to_value(&WorldConfig::default()).to_json()).map(|_| ()), Ok(()));
    }
}
