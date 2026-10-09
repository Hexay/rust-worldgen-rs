use super::returns_early;
use crate::formats::json;

fn fields(body: &str) -> json::Value {
    json::parse(body).unwrap()
}

/// "Mountains" carries `MinWorldSize` 5000 on the instance while `mountain_1`'s own
/// `MonumentInfo.MinWorldSize` is 0, so only the instance field keeps it off a 4500 map.
#[test]
fn the_instance_min_world_size_returns_before_any_prefab_loads() {
    let mountains = fields(r#"{"ResourceFolder":"mountain","MinWorldSize":5000,"NexusOnly":false}"#);
    assert!(returns_early(&mountains, 4500));
    assert!(!returns_early(&mountains, 5000), "the C# compares with <, so 5000 itself runs");
    assert!(!returns_early(&fields(r#"{"ResourceFolder":"monument"}"#), 1000));
}

/// No nexus world is generated here, so a `NexusOnly` instance always returns.
#[test]
fn a_nexus_only_instance_returns_off_nexus() {
    assert!(returns_early(&fields(r#"{"NexusOnly":true,"MinWorldSize":0}"#), 4500));
}

/// Against the game: every `PlaceMonuments`/`PlaceMonumentsRoadside` row of the 289 schedule that
/// [`returns_early`] says returns added nothing, and the control is that one such row exists
/// (Mountains @11 at 4500).
#[test]
#[cfg_attr(not(traces), ignore = "needs MAPX_TRACES")]
fn every_instance_that_returns_early_added_nothing_in_the_capture() {
    let mut early = 0;
    for (world, size) in [("25675327-4500-1337", 4500), ("25675327-1000-12345", 1000)] {
        let path = crate::testkit::trace(&format!("{world}/stages.jsonl"));
        let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        for line in text.lines().filter(|l| l.contains("\"PlaceMonuments")) {
            let record = json::parse(line).unwrap();
            let Some(fields) = record.get("fields") else { continue };
            if returns_early(fields, size) {
                early += 1;
                let added = record.get("addPrefab").and_then(json::Value::i64);
                assert_eq!(added, Some(0), "{world} order {:?}", record.get("order").and_then(json::Value::i64));
            }
        }
    }
    assert!(early > 0, "no instance returned early — the gate is untested");
}
