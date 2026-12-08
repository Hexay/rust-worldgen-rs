//! `mapx-overrides/1`: stage-instance fields, prefab component fields and statics set to non-vanilla
//! values — the file the probe applies (`probe/Overrides.cs`), read here so the port replays the same
//! writes at the same points. Format and probe semantics: docs/guides/CUSTOM-CAPTURES.md.
//!
//! Each section has the port equivalent of the probe's hook:
//! - `stages` patch a schedule record's `fields` before the walk ([`Overrides::apply_stage`]); the
//!   probe writes in `StagePrefix`, before the stage reads anything.
//! - `prefabs` patch a `monuments.json` record as it is read ([`Overrides::patch_record`]); the probe
//!   writes the asset at `FileSystem.LoadPrefabs`, before `FindPrefabNames` reads `Count`.
//! - `statics` replace a value the game derived once ([`statics`]): the axis angles and
//!   `World.Config`'s jungle weight after `TerrainMeta.Init`, river widths after `GenerateRiverLayout`.
//!
//! JSON numbers stay f64 until a reader narrows them, as Newtonsoft's `ToObject` does; never parse
//! straight to f32. A rule this module cannot apply is refused at parse, never skipped.

mod prefab;
mod statics;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use crate::formats::json::{self, object, Value};

pub const FORMAT: &str = "mapx-overrides/1";

/// `(member, value)` in document order; a member may be a dotted path.
pub type Set = Vec<(String, Value)>;

#[derive(Clone, Debug, PartialEq)]
pub struct StageRule {
    /// Short type name of the `ProceduralComponent`, as `stages.jsonl`'s `type` ends.
    pub kind: String,
    pub matching: Set,
    pub set: Set,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PrefabRule {
    /// Lowercased; matches a prefab whose lowercased path contains it.
    pub path: String,
    pub component: String,
    pub set: Set,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StaticRule {
    pub after: String,
    pub kind: String,
    pub set: Set,
}

#[derive(Clone, Debug, Default)]
pub struct Overrides {
    pub stages: Vec<StageRule>,
    pub prefabs: Vec<PrefabRule>,
    pub statics: Vec<StaticRule>,
    /// Records each prefab rule patched, by rule index. Shared by clones: one run, one tally.
    hits: Arc<Mutex<BTreeMap<usize, usize>>>,
}

impl PartialEq for Overrides {
    fn eq(&self, other: &Self) -> bool {
        (&self.stages, &self.prefabs, &self.statics) == (&other.stages, &other.prefabs, &other.statics)
    }
}

impl Overrides {
    pub fn new(stages: Vec<StageRule>, prefabs: Vec<PrefabRule>, statics: Vec<StaticRule>) -> Overrides {
        Overrides { stages, prefabs, statics, hits: Arc::default() }
    }

    pub fn is_empty(&self) -> bool {
        self.stages.is_empty() && self.prefabs.is_empty() && self.statics.is_empty()
    }

    /// Applies every stage rule matching `class` and `fields`, returning the indices that hit.
    /// `where` is tested against the values before this record's writes, as the probe tests the
    /// live instance before `Apply`.
    pub fn apply_stage(&self, class: &str, fields: &mut Value) -> Result<Vec<usize>, String> {
        let matched: Vec<usize> = self
            .stages
            .iter()
            .enumerate()
            .filter(|(_, rule)| rule.kind == class && rule.matching.iter().all(|(k, v)| fields.path(k).is_some_and(|a| same(a, v))))
            .map(|(i, _)| i)
            .collect();
        for &i in &matched {
            for (member, value) in &self.stages[i].set {
                write(fields, member, value).map_err(|e| format!("overrides: stages[{i}] {class}.{member}: {e}"))?;
            }
        }
        Ok(matched)
    }

    /// Prefab rules that patched no record so far — the probe's zero-hit audit, which in the game
    /// also fires for a prefab whose stage returned before loading its folder.
    pub fn unmatched_prefabs(&self) -> Vec<usize> {
        let hits = self.hits.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        (0..self.prefabs.len()).filter(|i| !hits.contains_key(i)).collect()
    }

    fn hit(&self, rule: usize) {
        *self.hits.lock().unwrap_or_else(std::sync::PoisonError::into_inner).entry(rule).or_default() += 1;
    }

    /// The document, in the file format: hand it to the probe as `-Overrides`.
    pub fn to_value(&self) -> Value {
        let set = |set: &Set| Value::Object(set.iter().cloned().collect());
        let string = |s: &str| Value::String(s.to_string());
        object([
            ("format", string(FORMAT)),
            ("stages", Value::Array(self.stages.iter().map(|r| {
                let mut pairs = vec![("type", string(&r.kind)), ("set", set(&r.set))];
                if !r.matching.is_empty() {
                    pairs.push(("where", set(&r.matching)));
                }
                object(pairs)
            }).collect())),
            ("prefabs", Value::Array(self.prefabs.iter().map(|r| {
                object([("path", string(&r.path)), ("component", string(&r.component)), ("set", set(&r.set))])
            }).collect())),
            ("statics", Value::Array(self.statics.iter().map(|r| {
                object([("after", string(&r.after)), ("type", string(&r.kind)), ("set", set(&r.set))])
            }).collect())),
        ])
    }
}

/// Parses and checks a `mapx-overrides/1` document; every rule must be one the port applies.
pub fn parse(text: &str) -> Result<Overrides, String> {
    let root = json::parse(text)?;
    if root.get("format").and_then(Value::string) != Some(FORMAT) {
        return Err(format!("format must be {FORMAT}"));
    }
    let mut overrides = Overrides::default();
    for (i, rule) in section(&root, "stages")?.iter().enumerate() {
        let at = format!("stages[{i}]");
        overrides.stages.push(StageRule {
            kind: required(rule, "type", &at)?,
            matching: members(rule.get("where"), &at, false)?,
            set: members(rule.get("set"), &at, true)?,
        });
    }
    for (i, rule) in section(&root, "prefabs")?.iter().enumerate() {
        let at = format!("prefabs[{i}]");
        let parsed = PrefabRule {
            path: required(rule, "path", &at)?.to_lowercase(),
            component: required(rule, "component", &at)?,
            set: members(rule.get("set"), &at, true)?,
        };
        for (member, value) in &parsed.set {
            prefab::check(&parsed.component, member, value).map_err(|e| format!("{at}: {e}"))?;
        }
        overrides.prefabs.push(parsed);
    }
    for (i, rule) in section(&root, "statics")?.iter().enumerate() {
        let at = format!("statics[{i}]");
        let parsed = StaticRule { after: required(rule, "after", &at)?, kind: required(rule, "type", &at)?, set: members(rule.get("set"), &at, true)? };
        statics::check(&parsed).map_err(|e| format!("{at}: {e}"))?;
        overrides.statics.push(parsed);
    }
    Ok(overrides)
}

/// The capture's own `overrides.json`, or none. Re-applying it to records the capture already
/// holds is harmless: every write is absolute.
pub fn recorded(trace: &std::path::Path) -> Result<Overrides, String> {
    let path = trace.join("overrides.json");
    match std::fs::read_to_string(&path) {
        Ok(text) => parse(&text).map_err(|e| format!("{}: {e}", path.display())),
        Err(_) => Ok(Overrides::default()),
    }
}

fn section<'a>(root: &'a Value, key: &str) -> Result<&'a [Value], String> {
    match root.get(key) {
        None | Some(Value::Null) => Ok(&[]),
        Some(Value::Array(items)) => Ok(items),
        Some(_) => Err(format!("{key} must be an array")),
    }
}

fn required(rule: &Value, key: &str, at: &str) -> Result<String, String> {
    rule.get(key).and_then(Value::string).map(str::to_string).ok_or_else(|| format!("{at}: missing {key}"))
}

fn members(value: Option<&Value>, at: &str, needed: bool) -> Result<Set, String> {
    match value {
        Some(Value::Object(map)) if !(needed && map.is_empty()) => Ok(map.iter().map(|(k, v)| (k.clone(), v.clone())).collect()),
        None | Some(Value::Null) if !needed => Ok(Vec::new()),
        _ => Err(format!("{at}: {} must be a non-empty object", if needed { "set" } else { "where" })),
    }
}

/// The probe's `Matches`: a string compares as text against the value's description (enums by
/// name), anything else by value.
fn same(actual: &Value, expected: &Value) -> bool {
    match (actual, expected) {
        (Value::Number(a), Value::String(e)) => format!("{a}") == *e,
        (Value::Bool(a), Value::String(e)) => (if *a { "True" } else { "False" }) == e,
        _ => actual == expected,
    }
}

fn path_mut<'a>(value: &'a mut Value, dotted: &str) -> Option<&'a mut Value> {
    dotted.split('.').try_fold(value, |value, key| match value {
        Value::Object(map) => map.get_mut(key),
        _ => None,
    })
}

/// Sets an existing member to a value of the same JSON kind — `stages.jsonl` writes enums as
/// names, so a number for an enum member would reach a reader that expects text.
fn write(target: &mut Value, member: &str, value: &Value) -> Result<(), String> {
    let slot = path_mut(target, member).ok_or("no such member in the record")?;
    let compatible = matches!(
        (&*slot, value),
        (Value::Number(_), Value::Number(_)) | (Value::String(_), Value::String(_)) | (Value::Bool(_), Value::Bool(_))
    );
    if !compatible {
        return Err(format!("{} cannot take {}", slot.to_json(), value.to_json()));
    }
    *slot = value.clone();
    Ok(())
}
