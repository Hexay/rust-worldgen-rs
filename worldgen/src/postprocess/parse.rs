//! `--post FILE.json` → [`PostOps`]. Field names follow RustMaps' `CustomMapSettings` where one
//! exists; anything unknown or unsupported is rejected by name rather than ignored.
//!
//! ```json
//! { "seed": 1337, "heightmapResolution": "Half", "splatmapResolution": "Full",
//!   "blockedPrefabs": [ { "name": "rock", "percent": 50 } ],
//!   "monuments": [ { "match": "launch_site",
//!     "flattenTerrain": { "enabled": true, "distance": 120, "strength": "Max", "scope": "FromMonument" },
//!     "nearbyPrefabRules": [ { "name": "rock", "distance": 80, "percent": 100 } ],
//!     "customPrefab": { "enabled": true, "map": "outpost-custom.map", "margin": 50 } } ] }
//! ```

use std::collections::BTreeMap;
use std::path::Path;

use crate::formats::json::{self, Value};

use super::ops::{CustomPrefab, Flatten, PostOps, Remove, Resolution, Strength, Thin, CUSTOM_DEFAULT_MARGIN};

const FLATTEN_DEFAULT_DISTANCE: f32 = 120.0;

pub fn file(path: &Path) -> Result<PostOps, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let base = path.parent().unwrap_or(Path::new("."));
    text_relative(&text, base).map_err(|e| format!("{}: {e}", path.display()))
}

/// Relative `customPrefab.map` paths resolve against `base`.
pub fn text_relative(text: &str, base: &Path) -> Result<PostOps, String> {
    let root = json::parse(text)?;
    let top = object(&root, "the config", &[
        "seed", "heightmapResolution", "splatmapResolution", "blockedPrefabs", "monuments",
    ])?;
    let mut ops = PostOps {
        seed: match top.get("seed") {
            None | Some(Value::Null) => 0,
            Some(v) => v.i64().filter(|n| (0..=u32::MAX as i64).contains(n)).ok_or("seed: want a u32")? as u32,
        },
        heightmap: resolution(top.get("heightmapResolution"), "heightmapResolution")?,
        splatmap: resolution(top.get("splatmapResolution"), "splatmapResolution")?,
        ..Default::default()
    };
    for (i, entry) in list(top.get("blockedPrefabs")).iter().enumerate() {
        ops.remove.push(blocked(entry).map_err(|e| format!("blockedPrefabs[{i}]: {e}"))?);
    }
    for (i, entry) in list(top.get("monuments")).iter().enumerate() {
        monument(entry, base, &mut ops).map_err(|e| format!("monuments[{i}]: {e}"))?;
    }
    Ok(ops)
}

/// The inverse of [`text_relative`]: one `monuments` entry per op, in `steps` order, so the same
/// rule keeps the same index and therefore the same selection stream.
pub fn to_value(ops: &PostOps) -> Value {
    use json::object;
    let num = |v: f32| Value::Number(v as f64);
    let entry = |target: &str, key: &str, body: Value| object([("match", Value::String(target.into())), (key, body)]);
    let mut monuments: Vec<Value> = ops.thin.iter().map(|t| entry(&t.around, "nearbyPrefabRules", Value::Array(vec![object([
        ("name", Value::String(t.name.clone())),
        ("percent", Value::Number(t.percent.into())),
        ("distance", num(t.distance)),
    ])]))).collect();
    monuments.extend(ops.custom.iter().map(|c| entry(&c.target, "customPrefab", object([
        ("enabled", Value::Bool(true)),
        ("map", Value::String(c.map.display().to_string())),
        ("margin", num(c.margin)),
    ]))));
    monuments.extend(ops.flatten.iter().map(|f| entry(&f.target, "flattenTerrain", object([
        ("enabled", Value::Bool(true)),
        ("distance", num(f.distance)),
        ("strength", Value::String(format!("{:?}", f.strength))),
        ("scope", Value::String("FromMonument".into())),
    ]))));
    object([
        ("seed", Value::Number(ops.seed.into())),
        ("heightmapResolution", Value::String(format!("{:?}", ops.heightmap))),
        ("splatmapResolution", Value::String(format!("{:?}", ops.splatmap))),
        ("blockedPrefabs", Value::Array(ops.remove.iter().map(|r| object([
            ("name", Value::String(r.name.clone())),
            ("percent", Value::Number(r.percent.into())),
        ])).collect())),
        ("monuments", Value::Array(monuments)),
    ])
}

fn object<'a>(value: &'a Value, what: &str, known: &[&str]) -> Result<&'a BTreeMap<String, Value>, String> {
    let Value::Object(map) = value else { return Err(format!("{what} must be an object")) };
    if let Some(key) = map.keys().find(|k| !known.contains(&k.as_str())) {
        return Err(format!("unsupported field {key:?} (supported: {})", known.join(", ")));
    }
    Ok(map)
}

fn list(value: Option<&Value>) -> &[Value] {
    value.map(Value::array).unwrap_or(&[])
}

fn resolution(value: Option<&Value>, what: &str) -> Result<Resolution, String> {
    match value {
        None | Some(Value::Null) => Ok(Resolution::Full),
        Some(v) => v.string().and_then(Resolution::parse)
            .ok_or(format!("{what}: want Full, Half, Quarter or Eighth")),
    }
}

fn name(map: &BTreeMap<String, Value>) -> Result<String, String> {
    let name = map.get("name").and_then(Value::string).ok_or("name: want a non-empty string")?;
    if name.is_empty() {
        return Err("name: want a non-empty string".into());
    }
    Ok(name.to_lowercase())
}

/// `percent`: absent or null is 100. 0 means "remove only `children`", which is not supported.
fn percent(map: &BTreeMap<String, Value>) -> Result<u8, String> {
    if map.get("children").is_some_and(|c| !matches!(c, Value::Null)) {
        return Err("children (pieces inside a prefab) are not supported: the .map holds whole prefabs only".into());
    }
    match map.get("percent") {
        None | Some(Value::Null) => Ok(100),
        Some(v) => match v.i64() {
            Some(0) => Err("percent 0 only removes children, which are not supported".into()),
            Some(p @ 1..=100) => Ok(p as u8),
            _ => Err("percent: want an integer 1..100".into()),
        },
    }
}

fn blocked(entry: &Value) -> Result<Remove, String> {
    if entry.string().is_some() {
        return Err("a plain string is the game's PrefabBlacklist (world config, re-rolls placement), not a \
                    post-op; use {\"name\", \"percent\"} to delete after generation"
            .into());
    }
    let map = object(entry, "an entry", &["name", "percent", "children"])?;
    Ok(Remove { name: name(map)?, percent: percent(map)? })
}

fn monument(entry: &Value, base: &Path, ops: &mut PostOps) -> Result<(), String> {
    let map = object(entry, "an entry", &["match", "flattenTerrain", "nearbyPrefabRules", "customPrefab"])?;
    let target = map.get("match").and_then(Value::string).filter(|s| !s.is_empty())
        .ok_or("match: want a substring of the monument's prefab path")?.to_lowercase();
    if let Some(flatten) = map.get("flattenTerrain").filter(|v| enabled(v)) {
        ops.flatten.push(flatten_terrain(flatten, &target).map_err(|e| format!("flattenTerrain: {e}"))?);
    }
    for (i, rule) in list(map.get("nearbyPrefabRules")).iter().enumerate() {
        let fields = object(rule, "a rule", &["name", "percent", "distance", "children"])
            .map_err(|e| format!("nearbyPrefabRules[{i}]: {e}"))?;
        let distance = fields.get("distance").and_then(Value::f32).filter(|d| *d >= 0.0)
            .ok_or(format!("nearbyPrefabRules[{i}]: distance: want metres >= 0"))?;
        ops.thin.push(Thin {
            around: target.clone(),
            name: name(fields).map_err(|e| format!("nearbyPrefabRules[{i}]: {e}"))?,
            percent: percent(fields).map_err(|e| format!("nearbyPrefabRules[{i}]: {e}"))?,
            distance,
        });
    }
    if let Some(custom) = map.get("customPrefab").filter(|v| enabled(v)) {
        let fields = object(custom, "customPrefab", &["enabled", "id", "map", "margin"])?;
        if fields.contains_key("id") {
            return Err("customPrefab.id names a prefab in RustMaps' upload store; pass the RustEdit .map as \
                        customPrefab.map instead".into());
        }
        let file = fields.get("map").and_then(Value::string).ok_or("customPrefab.map: want a .map path")?;
        ops.custom.push(CustomPrefab {
            target,
            map: base.join(file),
            margin: match fields.get("margin") {
                None | Some(Value::Null) => CUSTOM_DEFAULT_MARGIN,
                Some(v) => v.f32().filter(|m| *m >= 0.0).ok_or("customPrefab.margin: want metres >= 0")?,
            },
        });
    }
    Ok(())
}

/// RustMaps sends a disabled sub-object rather than omitting it.
fn enabled(value: &Value) -> bool {
    !matches!(value, Value::Null) && value.get("enabled").and_then(Value::bool) != Some(false)
}

fn flatten_terrain(value: &Value, target: &str) -> Result<Flatten, String> {
    let map = object(value, "flattenTerrain", &["enabled", "distance", "strength", "scope"])?;
    match map.get("scope").map(|v| (v, v.string())) {
        None | Some((Value::Null, _)) | Some((_, Some("FromMonument"))) => {}
        Some((_, Some(scope @ ("OutsideNoBuildZone" | "ThroughNoBuildZone")))) => {
            return Err(format!(
                "scope {scope} is not supported: it needs each monument's no-build volume, which no \
                 capture records; use FromMonument"
            ))
        }
        Some(_) => return Err("scope: want FromMonument".into()),
    }
    let distance = match map.get("distance") {
        None | Some(Value::Null) => FLATTEN_DEFAULT_DISTANCE,
        Some(v) => v.f32().filter(|d| (30.0..=600.0).contains(d)).ok_or("distance: want 30..600 m")?,
    };
    let strength = match map.get("strength") {
        None | Some(Value::Null) => Strength::Max,
        Some(v) => v.string().and_then(Strength::parse).ok_or("strength: want Subtle, Balanced, Strong or Max")?,
    };
    Ok(Flatten { target: target.to_string(), distance, strength })
}
