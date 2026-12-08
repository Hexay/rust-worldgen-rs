//! Prefab component rules → the `monuments.json` record keys the port reads them from
//! (`prefab::monument::one`, `prefab::terrain_checks::read_filters`).

use crate::formats::json::Value;

use super::{path_mut, Overrides};

const PRIORITIES: [&str; 5] = ["Lowest", "Low", "Default", "High", "Highest"];
const TIERS: [(&str, i64); 3] = [("Tier0", 1), ("Tier1", 2), ("Tier2", 4)];
const FILTER_MEMBERS: [&str; 5] = ["SplatType", "BiomeType", "TopologyAny", "TopologyAll", "TopologyNot"];

/// Whether the port models `component.member = value`; the error names what it cannot.
pub(super) fn check(component: &str, member: &str, value: &Value) -> Result<(), String> {
    let ok = match (component, member) {
        ("PrefabParameters", "Count") => value.number().is_some_and(|n| n as f32 >= 1.0),
        ("PrefabParameters", "Priority") => priority(value).is_some(),
        ("MonumentInfo", "Tier") => tier(value).is_some(),
        ("MonumentInfo", "MinWorldSize") => value.number().is_some(),
        ("TerrainFilter", "CheckTopologyRadius") => value.number().is_some(),
        ("TerrainFilter", "CheckPlacementMap" | "CheckTerrainBounds") => value.bool().is_some(),
        ("TerrainFilter", filter) => {
            filter.strip_prefix("Filter.").is_some_and(|m| FILTER_MEMBERS.contains(&m)) && flags_text(value).is_some()
        }
        _ => return Err(format!("{component}.{member} is not modelled")),
    };
    if ok { Ok(()) } else { Err(format!("{component}.{member} cannot take {}", value.to_json())) }
}

impl Overrides {
    /// Applies every prefab rule whose path the record's lowercased name contains. A record with no
    /// `PrefabParameters` has nothing for that component's rules to write, as in the game.
    pub fn patch_record(&self, record: &mut Value) {
        let name = record.get("name").and_then(Value::string).unwrap_or_default().to_lowercase();
        for (i, rule) in self.prefabs.iter().enumerate() {
            if !name.contains(&rule.path) {
                continue;
            }
            let wrote = match rule.component.as_str() {
                "PrefabParameters" if record.get("hasParameters").and_then(Value::bool) == Some(false) => false,
                "TerrainFilter" => {
                    let filters = record.get_mut_array("terrainFilters");
                    for filter in filters.iter_mut() {
                        rule.set.iter().for_each(|(member, value)| terrain_filter(filter, member, value));
                    }
                    !filters.is_empty()
                }
                _ => {
                    rule.set.iter().for_each(|(member, value)| component(record, member, value));
                    true
                }
            };
            if wrote {
                self.hit(i);
            }
        }
    }
}

fn component(record: &mut Value, member: &str, value: &Value) {
    let number = |n: f64| Value::Number(n);
    match member {
        // `FindPrefabNames` adds the name while `(float)j < Count`: ceil, in f32.
        "Count" => record.insert("count", number(f64::from((value.number().unwrap_or(1.0) as f32).ceil()))),
        "Priority" => {
            let raw = priority(value).unwrap_or(2);
            record.insert("priorityRaw", number(raw as f64));
            // The score's `PrefabPriority + 1` — see `prefab::monument::MonumentPrefab::priority`.
            record.insert("priority", number(raw as f64 + 1.0));
        }
        "Tier" => record.info().insert("Tier", number(tier(value).unwrap_or(-1) as f64)),
        "MinWorldSize" => record.info().insert("MinWorldSize", number(value.number().unwrap_or(0.0).trunc())),
        _ => {}
    }
}

fn terrain_filter(filter: &mut Value, member: &str, value: &Value) {
    let stored = match flags_text(value) {
        Some(text) if member.starts_with("Filter.") => Value::String(text),
        _ => value.clone(),
    };
    if let Some(slot) = path_mut(filter, member) {
        *slot = stored;
    }
}

fn priority(value: &Value) -> Option<i64> {
    match value {
        Value::String(name) => PRIORITIES.iter().position(|p| p == name).map(|i| i as i64),
        // 5 is `Highest + 1`, which rustmapgen's mod writes for a monument it places first.
        Value::Number(n) if n.fract() == 0.0 && (0.0..=5.0).contains(n) => Some(*n as i64),
        _ => None,
    }
}

/// A `MonumentTier` mask from a number or `"Tier0, Tier2"`.
fn tier(value: &Value) -> Option<i64> {
    match value {
        Value::Number(n) if n.fract() == 0.0 => Some(*n as i64),
        Value::String(text) => text.trim().parse().ok().or_else(|| {
            text.split(',').map(str::trim).try_fold(0, |mask, name| Some(mask | TIERS.iter().find(|(n, _)| *n == name)?.1))
        }),
        _ => None,
    }
}

/// A `SpawnFilter` flags member as the dump writes it: names, or the integer as text.
fn flags_text(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(n) if n.fract() == 0.0 => Some(format!("{}", *n as i64)),
        _ => None,
    }
}

trait RecordExt {
    fn insert(&mut self, key: &str, value: Value);
    fn info(&mut self) -> &mut Value;
    fn get_mut_array(&mut self, key: &str) -> &mut [Value];
}

impl RecordExt for Value {
    fn insert(&mut self, key: &str, value: Value) {
        if let Value::Object(map) = self {
            map.insert(key.to_string(), value);
        }
    }

    fn info(&mut self) -> &mut Value {
        if let Value::Object(map) = self {
            let info = map.entry("monumentInfo".to_string()).or_insert(Value::Null);
            if !matches!(info, Value::Object(_)) {
                *info = Value::Object(Default::default());
            }
            return info;
        }
        self
    }

    fn get_mut_array(&mut self, key: &str) -> &mut [Value] {
        match self {
            Value::Object(map) => match map.get_mut(key) {
                Some(Value::Array(items)) => items,
                _ => &mut [],
            },
            _ => &mut [],
        }
    }
}
