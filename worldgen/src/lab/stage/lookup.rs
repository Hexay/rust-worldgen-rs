//! Finding a stage's record and boundary snapshots in a trace.

use std::path::Path;

use worldgen::formats::json::{self, Value};
use worldgen::formats::snapshots::snapshot_dir;

/// The `-in` and `-out` directories for one order. `snapshot_dir` resolves a dedup pointer, so an
/// `-in` written as `same-as.txt` reads as the previous stage's output without the caller caring.
pub(super) fn boundary(snapshots: &Path, order: u32, class: &str) -> Result<(std::path::PathBuf, std::path::PathBuf), String> {
    let name = format!("{order:03}-{class}");
    let input = snapshot_dir(snapshots, &format!("{name}-in"))
        .ok_or_else(|| format!("no {name}-in snapshot in {}", snapshots.display()))?;
    let truth = snapshot_dir(snapshots, &name)
        .ok_or_else(|| format!("no {name} snapshot in {}", snapshots.display()))?;
    Ok((input, truth))
}

pub(super) fn stage_record(trace: &Path, order: u32) -> Result<Value, String> {
    let path = trace.join("stages.jsonl");
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    for line in text.lines() {
        let record = match json::parse(line) {
            Ok(record) => record,
            Err(_) => continue,
        };
        let is_stage = record.get("kind").and_then(text_of) == Some("stage".to_string());
        if is_stage && record.get("order").and_then(number) == Some(order as f64) {
            return Ok(record);
        }
    }
    Err(format!("no stage record at order {order} in {}", path.display()))
}

pub(super) fn text(value: &Value) -> Option<String> {
    text_of(value)
}

fn text_of(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        _ => None,
    }
}

pub(super) fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Number(number) => Some(*number),
        _ => None,
    }
}
