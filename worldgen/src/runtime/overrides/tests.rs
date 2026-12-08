use super::{parse, Overrides};
use crate::formats::json::{self, Value};

const FISHING: &str = r#"{
  "format": "mapx-overrides/1",
  "stages": [ { "type": "PlaceMonuments", "where": { "Description": "Fishing Villages" }, "set": { "MinDistanceSameType": 100 } } ],
  "prefabs": [
    { "path": "monument/fishing_village/fishing_village_b.prefab", "component": "PrefabParameters", "set": { "Count": 4 } },
    { "path": "monument/fishing_village/fishing_village_b.prefab", "component": "TerrainFilter", "set": { "CheckTopologyRadius": 12.5 } }
  ],
  "statics": [ { "after": "TerrainMeta:Init", "type": "TerrainMeta", "set": { "BiomeAxisAngle": 90 } } ]
}"#;

fn fishing() -> Overrides {
    parse(FISHING).expect("the probe's own file parses")
}

#[test]
fn a_stage_rule_writes_only_the_instance_its_where_names() {
    let o = fishing();
    let mut fishing = json::parse(r#"{"Description":"Fishing Villages","MinDistanceSameType":500}"#).unwrap();
    let mut harbor = json::parse(r#"{"Description":"Harbors","MinDistanceSameType":500}"#).unwrap();
    assert_eq!(o.apply_stage("PlaceMonuments", &mut fishing).unwrap(), vec![0]);
    assert!(o.apply_stage("PlaceMonuments", &mut harbor).unwrap().is_empty());
    assert!(o.apply_stage("PlaceMonumentsRoadside", &mut fishing.clone()).unwrap().is_empty());
    assert_eq!(fishing.get("MinDistanceSameType").and_then(Value::i64), Some(100));
    assert_eq!(harbor.get("MinDistanceSameType").and_then(Value::i64), Some(500));
}

#[test]
fn a_stage_write_must_land_on_an_existing_member_of_its_kind() {
    let text = FISHING.replace("\"MinDistanceSameType\": 100", "\"MinDistanceSameType\": \"Max\"");
    let mut fields = json::parse(r#"{"Description":"Fishing Villages","MinDistanceSameType":500}"#).unwrap();
    assert!(parse(&text).unwrap().apply_stage("PlaceMonuments", &mut fields).is_err());
    let mut missing = json::parse(r#"{"Description":"Fishing Villages"}"#).unwrap();
    assert!(fishing().apply_stage("PlaceMonuments", &mut missing).is_err());
}

#[test]
fn prefab_rules_patch_the_record_keys_the_port_reads() {
    let o = fishing();
    let mut record = json::parse(
        r#"{"name":"assets/bundled/prefabs/autospawn/monument/fishing_village/fishing_village_b.prefab","count":1,
            "terrainFilters":[{"CheckTopologyRadius":0.0},{"CheckTopologyRadius":0.0}]}"#,
    )
    .unwrap();
    let mut other = json::parse(r#"{"name":"assets/bundled/prefabs/autospawn/monument/fishing_village/fishing_village_a.prefab","count":1}"#).unwrap();
    assert_eq!(o.unmatched_prefabs(), vec![0, 1]);
    o.patch_record(&mut record);
    o.patch_record(&mut other);
    assert_eq!(record.get("count").and_then(Value::i64), Some(4));
    assert!(record.get("terrainFilters").unwrap().array().iter().all(|f| f.get("CheckTopologyRadius").and_then(Value::f32) == Some(12.5)));
    assert_eq!(other.get("count").and_then(Value::i64), Some(1));
    assert!(o.unmatched_prefabs().is_empty());
}

#[test]
fn count_is_the_number_of_names_find_prefab_names_adds() {
    let o = parse(&FISHING.replace("\"Count\": 4", "\"Count\": 2.25")).unwrap();
    let mut record = json::parse(r#"{"name":"x/monument/fishing_village/fishing_village_b.prefab","count":1}"#).unwrap();
    o.patch_record(&mut record);
    assert_eq!(record.get("count").and_then(Value::i64), Some(3));
}

#[test]
fn priority_sets_both_the_sort_key_and_the_score() {
    let text = r#"{"format":"mapx-overrides/1","prefabs":[{"path":"launch_site","component":"PrefabParameters","set":{"Priority":"Highest"}},
        {"path":"launch_site","component":"MonumentInfo","set":{"Tier":"Tier0, Tier2"}}]}"#;
    let o = parse(text).unwrap();
    let mut record = json::parse(r#"{"name":"monument/xlarge/launch_site_1.prefab","priority":3,"priorityRaw":2,"monumentInfo":{"Tier":"-1"}}"#).unwrap();
    o.patch_record(&mut record);
    assert_eq!(record.get("priorityRaw").and_then(Value::i64), Some(4));
    assert_eq!(record.get("priority").and_then(Value::i64), Some(5));
    assert_eq!(record.path("monumentInfo.Tier").and_then(Value::i64), Some(5));
}

#[test]
fn a_record_without_prefab_parameters_takes_no_parameter_write() {
    let o = fishing();
    let mut record = json::parse(r#"{"name":"monument/fishing_village/fishing_village_b.prefab","count":1,"hasParameters":false}"#).unwrap();
    o.patch_record(&mut record);
    assert_eq!(record.get("count").and_then(Value::i64), Some(1));
}

#[test]
fn statics_replace_the_derived_angles() {
    assert_eq!(fishing().axis_angles(180.0, 292.0), (180.0, 90.0));
    assert_eq!(Overrides::default().axis_angles(180.0, 292.0), (180.0, 292.0));
}

#[test]
fn statics_set_the_jungle_weight_and_river_widths_and_nothing_else() {
    let o = parse(
        r#"{"format":"mapx-overrides/1","statics":[
            {"after":"TerrainMeta:Init","type":"World","set":{"Config.PercentageBiomeJungle":0.1}},
            {"after":"GenerateRiverLayout:Process","type":"TerrainMeta","set":{"Path.Rivers[].Width":12.5}}]}"#,
    )
    .unwrap();
    let vanilla = crate::runtime::config::WorldConfig::default();
    assert_eq!(o.world_config(&vanilla), crate::runtime::config::WorldConfig { biome_jungle: 0.1, ..vanilla.clone() });
    assert_eq!(o.river_width(), Some(12.5));
    assert_eq!(o.axis_angles(180.0, 292.0), (180.0, 292.0));
    assert_eq!(fishing().world_config(&vanilla), vanilla);
    assert_eq!(fishing().river_width(), None);
}

#[test]
fn what_the_port_cannot_apply_is_refused_at_parse() {
    for bad in [
        r#"{"format":"mapx-overrides/2"}"#,
        r#"{"format":"mapx-overrides/1","prefabs":[{"path":"x","component":"DecorComponent","set":{"Foo":1}}]}"#,
        r#"{"format":"mapx-overrides/1","prefabs":[{"path":"x","component":"PrefabParameters","set":{"Count":0}}]}"#,
        r#"{"format":"mapx-overrides/1","statics":[{"after":"TerrainMeta:Init","type":"TerrainMeta","set":{"Size":1}}]}"#,
        r#"{"format":"mapx-overrides/1","statics":[{"after":"GenerateRiverLayout:Process","type":"World","set":{"Config.PercentageBiomeJungle":1}}]}"#,
        r#"{"format":"mapx-overrides/1","stages":[{"type":"PlaceMonuments","set":{}}]}"#,
    ] {
        assert!(parse(bad).is_err(), "accepted {bad}");
    }
}

#[test]
fn the_document_round_trips() {
    let o = fishing();
    assert_eq!(parse(&o.to_value().to_json()).unwrap(), o);
}
