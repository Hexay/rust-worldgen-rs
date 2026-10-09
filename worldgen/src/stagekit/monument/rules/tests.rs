use super::*;

#[test]
fn top_level_objects_split_on_depth_not_on_braces_in_strings() {
    let text = r#"[ {"a":"{ } {"}, {"b":{"c":1}} ]"#;
    let slices = objects(text);
    assert_eq!(slices, vec![r#"{"a":"{ } {"}"#, r#"{"b":{"c":1}}"#]);
}

#[test]
fn an_escaped_quote_does_not_end_the_string() {
    let text = r#"[{"a":"x\"}"},{"b":2}]"#;
    assert_eq!(objects(text).len(), 2);
}

#[test]
fn a_record_whose_rule_arrays_are_all_empty_is_not_captured_rules() {
    let empty = json::parse(r#"{"terrainModifiers":[],"terrainChecks":[]}"#).unwrap();
    assert!(!has_rules(&empty));
    let some = json::parse(r#"{"terrainModifiers":[{}],"terrainChecks":[]}"#).unwrap();
    assert!(has_rules(&some));
}
