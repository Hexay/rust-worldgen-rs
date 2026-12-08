//! rustmapgen's `job.json` — the input of its `RustMapGen` Harmony mod, written by `recipe.py
//! compile` — as a `mapx-overrides/1` document for `generate --overrides`. The schedule supplies
//! which stage instances exist and the base distances `RelaxDistances` scales. Mapping, refusals
//! and the mod lines each mirrors: docs/guides/RUSTMAPGEN.md.

mod job;
#[cfg(test)]
mod tests;

use std::fmt;

use crate::custom::overrides::{Merge, Writes};
use crate::formats::json::{self, Value};
use crate::pipeline::Record;
use crate::runtime::overrides::Overrides;

use job::Job;

pub enum Refusal {
    Invalid(String),
    /// RFC 6901 pointers, in document order.
    Unsupported(Vec<String>),
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::Invalid(why) => write!(f, "invalid rustmapgen job: {why}"),
            Refusal::Unsupported(keys) => write!(f, "unsupported rustmapgen job key: {}", keys.join(", ")),
        }
    }
}

pub fn translate(text: &str, schedule: &[Record]) -> Result<Overrides, Refusal> {
    let (job, mut unsupported) = job::parse(&json::parse(text).map_err(Refusal::Invalid)?)?;
    if job.railside >= 0 && scheduled(schedule, "PlaceMonumentsRailside").next().is_some() {
        unsupported.push("/RailsideMinWorldSize".to_string());
    }
    if !unsupported.is_empty() {
        return Err(Refusal::Unsupported(unsupported));
    }
    let mut writes = Writes::default();
    for (kind, size) in [("GenerateRailRing", job.ring), ("GenerateRoadRing", job.road_ring)] {
        if size >= 0 && scheduled(schedule, kind).next().is_some() {
            set(&mut writes, kind, "", "MinWorldSize", size)?;
        }
    }
    for record in scheduled(schedule, "PlaceMonuments") {
        place_monuments(&job, record, &mut writes)?;
    }
    for kind in ["PlaceMonumentsRoadside", "PlaceMonumentsOffshore"] {
        for record in scheduled(schedule, kind) {
            if wants_folder(&job, folder(record)) {
                set(&mut writes, kind, folder(record), "MinWorldSize", 0)?;
            }
        }
    }
    for (fragment, raw) in &job.priority {
        writes.prefab(&fragment.to_lowercase(), "PrefabParameters", "Priority", Value::Number(*raw as f64));
    }
    for (fragment, size) in &job.min_world_size {
        writes.prefab(&fragment.to_lowercase(), "MonumentInfo", "MinWorldSize", Value::Number(*size as f64));
    }
    if job.jungle >= 0.0 {
        writes.jungle(f64::from(job.jungle.min(1.0)));
    }
    Ok(writes.finish())
}

/// The mod's `PlaceMonuments` prefix: the step rule, then `RelaxDistances` on the result.
fn place_monuments(job: &Job, record: &Record, writes: &mut Writes) -> Result<(), Refusal> {
    let folder = folder(record);
    let rule = job.step(folder);
    let mut same = (rule.distance_same >= 0).then_some(rule.distance_same);
    let mut other = (rule.distance_other >= 0).then_some(rule.distance_other);
    if job.relax > 0.0 && !job::approximately(job.relax, 1.0) {
        let base = |member: &str| record.fields.get(member).and_then(Value::i64).unwrap_or(0);
        // `Mathf.RoundToInt(int * float)`: one f32 product either way Mono evaluates it, then ties-to-even.
        let relax = |d: i64| ((d as f32) * job.relax).round_ties_even() as i64;
        same = Some(relax(same.unwrap_or_else(|| base("MinDistanceSameType"))));
        other = Some(relax(other.unwrap_or_else(|| base("MinDistanceDifferentType"))));
    }
    let members = [
        ("TargetCount", Some(rule.count).filter(|n| *n >= 0)),
        ("MinWorldSize", Some(rule.min_world_size).filter(|n| *n >= 0)),
        ("MinDistanceSameType", same),
        ("MinDistanceDifferentType", other),
    ];
    for (member, value) in members {
        if let Some(value) = value {
            set(writes, "PlaceMonuments", folder, member, value)?;
        }
    }
    Ok(())
}

/// The mod's `State.WantsFolder`: a monument fragment under one of the step's folders.
fn wants_folder(job: &Job, folder: &str) -> bool {
    folder.split(',').any(|f| !f.is_empty() && job.min_world_size.iter().any(|(k, _)| k.starts_with(&format!("{f}/"))))
}

fn set(writes: &mut Writes, kind: &str, folder: &str, member: &str, value: i64) -> Result<(), Refusal> {
    writes
        .stage(kind, folder, member, Value::Number(value as f64), Merge::Equal)
        .map_err(|()| Refusal::Invalid(format!("two {kind} stages share ResourceFolder {folder:?} but need different {member}")))
}

fn scheduled<'a>(schedule: &'a [Record], kind: &'a str) -> impl Iterator<Item = &'a Record> {
    schedule.iter().filter(move |r| r.class == kind)
}

fn folder(record: &Record) -> &str {
    record.fields.get("ResourceFolder").and_then(Value::string).unwrap_or("")
}
