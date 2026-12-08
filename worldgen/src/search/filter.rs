//! The filter file: RustMaps' `MapSearchQueryDTO` where this port can answer a field, plus
//! `monumentSpacing`, per-monument `minCount`, `islandMinArea` and `slack`. Unknown and unanswerable
//! fields are refused rather than ignored — a silently dropped term reads as a match.

use crate::formats::json::{self, Value};

use super::catalog;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Range {
    pub min: Option<f64>,
    pub max: Option<f64>,
}

impl Range {
    pub fn holds(&self, value: f64) -> bool {
        self.min.is_none_or(|min| value >= min) && self.max.is_none_or(|max| value <= max)
    }

    /// Whether `value` is out of range by more than `slack` — the provisional test.
    pub fn misses_by_more_than(&self, value: f64, slack: f64) -> bool {
        self.min.is_some_and(|min| value < min - slack) || self.max.is_some_and(|max| value > max + slack)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Land(Range),
    Biome(usize, Range),
    Islands(Range),
    Count { fragment: String, range: Range },
    /// Wanted: at least `min` placed, `min` of them in an allowed biome. NotWanted: `min == 0`
    /// and none placed.
    Monument { fragment: String, wanted: bool, min: usize, required: Vec<usize>, blocked: Vec<usize> },
    /// Every pair of placed prefabs matching any of `fragments` is at least `min` metres apart.
    Spacing { fragments: Vec<String>, min: f32 },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Term {
    /// The filter's own spelling, for reports.
    pub label: String,
    pub kind: Kind,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Filter {
    pub terms: Vec<Term>,
    pub island_min_area: f64,
    /// Percentage points a provisional share may sit outside its range before the seed is
    /// dropped — see `super::plan`. Calibrated in docs/guides/SEED-SEARCH.md.
    pub slack: Slack,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slack {
    pub land: f64,
    pub biome: f64,
}

pub const DEFAULT_ISLAND_MIN_AREA: f64 = 10_000.0;
/// About 1.5x the largest early-to-final drift measured; see docs/guides/SEED-SEARCH.md.
pub const DEFAULT_SLACK: Slack = Slack { land: 3.0, biome: 10.0 };

const OURS: &[&str] = &["landPercentageOfMap", "biomes", "islands", "largeMonuments", "monumentSpacing",
    "islandMinArea", "slack", "size"];

pub fn read(path: &std::path::Path, size: u32) -> Result<Filter, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    parse(&text, size).map_err(|e| format!("{}: {e}", path.display()))
}

pub fn parse(text: &str, size: u32) -> Result<Filter, String> {
    let root = json::parse(text)?;
    let Value::Object(fields) = &root else { return Err("the filter must be a JSON object".into()) };
    for key in fields.keys() {
        if catalog::UNSUPPORTED.contains(&key.as_str()) {
            return Err(format!("{key} is not answerable by this port"));
        }
        if !OURS.contains(&key.as_str()) && !catalog::COUNTS.iter().any(|(field, _)| field == key) {
            return Err(format!("unknown filter field {key}"));
        }
    }
    if let Some(range) = fields.get("size").map(range).transpose()? {
        if !range.holds(size as f64) {
            return Err(format!("the filter's size range excludes --size {size}"));
        }
    }
    let mut terms = Vec::new();
    if let Some(r) = fields.get("landPercentageOfMap") {
        terms.push(Term { label: "landPercentageOfMap".into(), kind: Kind::Land(range(r)?) });
    }
    for entry in root.get("biomes").map(Value::array).unwrap_or_default() {
        let name = entry.get("type").and_then(Value::string).ok_or("biomes[]: no type")?;
        let Some(settings) = entry.get("settings").filter(|v| **v != Value::Null) else { continue };
        terms.push(Term { label: format!("biomes.{name}"),
            kind: Kind::Biome(catalog::biome_channel(name)?, range(settings)?) });
    }
    if let Some(r) = fields.get("islands") {
        terms.push(Term { label: "islands".into(), kind: Kind::Islands(range(r)?) });
    }
    for (field, fragment) in catalog::COUNTS {
        if let Some(r) = fields.get(*field) {
            terms.push(Term { label: field.to_string(),
                kind: Kind::Count { fragment: fragment.to_string(), range: range(r)? } });
        }
    }
    for entry in root.get("largeMonuments").map(Value::array).unwrap_or_default() {
        if let Some(term) = monument(entry)? {
            terms.push(term);
        }
    }
    for entry in root.get("monumentSpacing").map(Value::array).unwrap_or_default() {
        terms.push(spacing(entry)?);
    }
    Ok(Filter {
        terms,
        island_min_area: number(&root, "islandMinArea")?.unwrap_or(DEFAULT_ISLAND_MIN_AREA),
        slack: Slack {
            land: root.get("slack").map(|s| number(s, "land")).transpose()?.flatten().unwrap_or(DEFAULT_SLACK.land),
            biome: root.get("slack").map(|s| number(s, "biome")).transpose()?.flatten().unwrap_or(DEFAULT_SLACK.biome),
        },
    })
}

fn number(root: &Value, key: &str) -> Result<Option<f64>, String> {
    match root.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(n)) => Ok(Some(*n)),
        Some(_) => Err(format!("{key} must be a number")),
    }
}

fn range(value: &Value) -> Result<Range, String> {
    let bound = |key| number(value, key);
    let range = Range { min: bound("min")?, max: bound("max")? };
    if let Value::Object(map) = value {
        if let Some(extra) = map.keys().find(|k| *k != "min" && *k != "max") {
            return Err(format!("a range takes min and max, not {extra}"));
        }
    }
    Ok(range)
}

fn biomes(entry: &Value, key: &str) -> Result<Vec<usize>, String> {
    entry.get(key).map(Value::array).unwrap_or_default().iter()
        .map(|b| catalog::biome_channel(b.string().ok_or(format!("{key}[] must be strings"))?))
        .collect()
}

fn monument(entry: &Value) -> Result<Option<Term>, String> {
    let name = entry.get("type").and_then(Value::string).ok_or("largeMonuments[]: no type")?;
    let status = entry.get("selectionStatus").and_then(Value::string).unwrap_or("Wanted");
    let wanted = match status {
        "Wanted" => true,
        "NotWanted" => false,
        "NoPreference" => return Ok(None),
        other => return Err(format!("{name}: selectionStatus {other:?}")),
    };
    let min = number(entry, "minCount")?.map_or(usize::from(wanted), |n| n as usize);
    let (required, blocked) = if wanted { (biomes(entry, "requiredBiomes")?, biomes(entry, "blockedBiomes")?) }
        else { (Vec::new(), Vec::new()) };
    Ok(Some(Term {
        label: format!("largeMonuments.{name}"),
        kind: Kind::Monument { fragment: catalog::fragment(name)?, wanted, min, required, blocked },
    }))
}

fn spacing(entry: &Value) -> Result<Term, String> {
    let names: Vec<&str> = entry.get("types").map(Value::array).unwrap_or_default().iter()
        .filter_map(Value::string).collect();
    if names.is_empty() {
        return Err("monumentSpacing[]: types is empty".into());
    }
    let min = number(entry, "minDistance")?.ok_or("monumentSpacing[]: no minDistance")? as f32;
    Ok(Term {
        label: format!("monumentSpacing[{}]>={min}", names.join(",")),
        kind: Kind::Spacing { fragments: names.iter().map(|n| catalog::fragment(n)).collect::<Result<_, _>>()?, min },
    })
}

/// Echo for a result line: the term labels in filter order.
pub fn labels(filter: &Filter) -> Value {
    Value::Array(filter.terms.iter().map(|t| Value::String(t.label.clone())).collect())
}

#[cfg(test)]
mod tests;
