//! Reading the stage list out of a trace's `stages.jsonl`.
//!
//! Split from the walk itself because deciding *what counts as a stage* is a question about the
//! capture format, not about chaining, and it is the half with a fixture to test against.

use std::path::Path;

use crate::formats::addprefab::Added;
use crate::formats::json::{self, Value};

pub struct Record {
    pub order: u32,
    pub class: String,
    pub description: Option<String>,
    pub seed: u32,
    pub fields: Value,
    /// What this stage cost the *game*, from the capture's own `ms`. The denominator the port's
    /// wall time only means something against: a stage the port runs in 16 s is a regression or a
    /// 1.1x win depending entirely on this column, and nothing else in the repo carries it.
    ///
    /// Wall time on the capture box under a profiling Harmony hook, so it is a scale, not a
    /// benchmark — but it is the same scale for every row, which is what the comparison needs.
    pub game_ms: f64,
    /// `World.AddPrefab` calls the game made during the stage.
    pub(crate) add_prefab: usize,
}

impl Record {
    /// `Class "Description"`, or the bare class when the instance has no description.
    pub fn label(&self) -> String {
        match &self.description {
            Some(description) => format!("{} \"{description}\"", self.class),
            None => self.class.clone(),
        }
    }
}

/// Every logical stage in the trace, in order.
pub fn stage_records(trace: &Path) -> Result<Vec<Record>, String> {
    let path = trace.join("stages.jsonl");
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let records = parse(&text);
    if records.is_empty() {
        return Err(format!("no stage records in {}", path.display()));
    }
    Ok(records)
}

/// `World.AddPrefab` calls the game made before `order`, summed over logical records only — an
/// override's nested `base.Process` record repeats its count, and [`parse`] drops it.
pub fn spawns_before(records: &[Record], order: u32) -> usize {
    records.iter().filter(|r| r.order < order).map(|r| r.add_prefab).sum()
}

/// The capture's own spawns before `order`: the first [`spawns_before`] of `prefabs.json`, which is
/// every `World.AddPrefab` in call order.
pub fn captured_spawns_before(trace: &Path, records: &[Record], order: u32) -> Result<Vec<Added>, String> {
    let all = crate::formats::addprefab::read(trace)?;
    let n = spawns_before(records, order);
    if n > all.len() {
        return Err(format!("stages.jsonl counts {n} AddPrefab before order {order}, prefabs.json holds {}", all.len()));
    }
    Ok(all.into_iter().take(n).collect())
}

/// The bare class name of a `type`/`declaredOn` value; stages.jsonl writes them fully qualified.
fn bare(record: &Value, key: &str) -> Option<String> {
    let name = record.get(key).and_then(Value::string)?;
    Some(name.rsplit('.').next().unwrap_or_default().to_string())
}

pub(crate) fn parse(text: &str) -> Vec<Record> {
    let stages: Vec<Value> = text
        .lines()
        .filter_map(|line| json::parse(line).ok())
        .filter(|record| record.get("kind").and_then(Value::string) == Some("stage"))
        .collect();
    // An override that calls `base.Process` is ONE stage the probe records twice — it patches both
    // methods. `PlaceJungleVines` is the case: walking its `PlaceDecorUniform` record too places
    // every vine twice. Keep the outermost record of the pair; a
    // record whose `declaredOn` differs but has no outer twin (`PlaceWaterTreatmentPipes`) is real.
    let outer: std::collections::HashSet<(String, i64)> = stages
        .iter()
        .filter(|r| bare(r, "declaredOn").is_some() && bare(r, "declaredOn") == bare(r, "type"))
        .filter_map(|r| Some((bare(r, "type")?, r.get("seedIn").and_then(Value::i64)?)))
        .collect();
    let inner_call = |r: &Value| {
        let (Some(declared), Some(class)) = (bare(r, "declaredOn"), bare(r, "type")) else { return false };
        let seed = r.get("seedIn").and_then(Value::i64);
        declared != class && seed.is_some_and(|seed| outer.contains(&(class, seed)))
    };
    let mut records: Vec<Record> = stages
        .into_iter()
        .filter(|record| !inner_call(record))
        // A null seedIn is not a logical stage. The mesh stages attach AddToHeightMap /
        // AddToWaterMap / AddToAlphaMap components that the trace records one per object, and they
        // have no seed, no snapshot boundary, and no ProceduralComponent behind them. Walking those
        // buries the real rows in noise.
        .filter(|record| record.get("seedIn").and_then(Value::i64).is_some())
        .filter_map(|record| {
            let fields = record.get("fields").cloned().unwrap_or(Value::Null);
            Some(Record {
                order: record.get("order").and_then(Value::i64)? as u32,
                // stages.jsonl records the fully-qualified name; the registry keys on the bare class.
                class: bare(&record, "type")?,
                description: fields.get("Description").and_then(Value::string).map(str::to_string),
                seed: record.get("seedIn").and_then(Value::i64).unwrap_or(0) as u32,
                game_ms: record.get("ms").and_then(Value::number).unwrap_or(0.0),
                add_prefab: record.get("addPrefab").and_then(Value::i64).unwrap_or(0) as usize,
                fields,
            })
        })
        .collect();
    records.sort_by_key(|record| record.order);
    records
}

#[cfg(test)]
mod tests {
    //! The record filter must drop the noise and never the real stages.

    use super::parse;

    const SAMPLE: &str = concat!(
        r#"{"kind":"shouldRun","order":1,"type":"GenerateHeight"}"#,
        "\n",
        r#"{"kind":"stage","order":45,"type":"Rust.World.GenerateRoadLayout","seedIn":12390,"ms":1.0,"fields":{"Description":"Road Layout"}}"#,
        "\n",
        r#"{"kind":"stage","order":175,"type":"AddToHeightMap","seedIn":null,"ms":2.6,"fields":{"DestroyGameObject":true}}"#,
        "\n",
        r#"{"kind":"stage","order":12,"type":"GenerateOceanTopology","seedIn":12357,"ms":3.0,"fields":{}}"#,
    );

    #[test]
    fn only_seeded_stage_records_are_walked() {
        let records = parse(SAMPLE);
        let orders: Vec<u32> = records.iter().map(|r| r.order).collect();
        // 175 is an AddToHeightMap component application, not a logical stage; 1 is a shouldRun probe.
        assert_eq!(orders, vec![12, 45], "walked {orders:?}");
    }

    /// The shape `stages.jsonl` has at 4500/1337 on build 25129933: one vine call recorded twice, and
    /// a pipes stage whose `declaredOn` differs from its type with no outer twin.
    const OVERRIDE: &str = concat!(
        r#"{"kind":"stage","order":81,"type":"PlaceWaterTreatmentPipes","declaredOn":"PlaceDecorRoadside","seedIn":900,"fields":{}}"#,
        "\n",
        r#"{"kind":"stage","order":163,"type":"PlaceJungleVines","declaredOn":"PlaceJungleVines","seedIn":1418,"fields":{}}"#,
        "\n",
        r#"{"kind":"stage","order":164,"type":"PlaceJungleVines","declaredOn":"PlaceDecorUniform","seedIn":1418,"fields":{}}"#,
    );

    #[test]
    fn an_override_calling_its_base_is_walked_once() {
        let orders: Vec<u32> = parse(OVERRIDE).iter().map(|r| r.order).collect();
        assert_eq!(orders, vec![81, 163], "walked {orders:?}");
        // Control: without the outer record, the inner one is a stage in its own right.
        let alone = OVERRIDE.lines().filter(|l| !l.contains("\"order\":163")).collect::<Vec<_>>().join("\n");
        let orders: Vec<u32> = parse(&alone).iter().map(|r| r.order).collect();
        assert_eq!(orders, vec![81, 164], "walked {orders:?}");
    }

    #[test]
    fn the_class_is_unqualified_and_the_description_survives() {
        let records = parse(SAMPLE);
        let road = records.iter().find(|r| r.order == 45).expect("road layout record");
        assert_eq!(road.class, "GenerateRoadLayout");
        assert_eq!(road.description.as_deref(), Some("Road Layout"));
        assert_eq!(road.seed, 12390);
    }
}
