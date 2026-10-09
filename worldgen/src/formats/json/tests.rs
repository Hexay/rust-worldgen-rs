use super::*;

/// The property `deflate` has to hold: parsing the deflated text with the same skip list gives
/// exactly what parsing the original with that list gives. Anything else and the cache serves a
/// different document from the file.
#[test]
fn deflating_then_skipping_matches_skipping_alone() {
    let full = r#"[{"a":1,"noise":{"x":[1,2,{"noise":"}"}]},"b":[3,{"noise":[4,5]},4]},{"noise":null,"c":"tail"}]"#;
    let deflated = deflate(full, &["noise"]);
    assert_eq!(
        format!("{:?}", parse_skipping(&deflated, &["noise"]).unwrap()),
        format!("{:?}", parse_skipping(full, &["noise"]).unwrap())
    );
    assert!(deflated.len() < full.len());
}

/// The streaming reader has to agree with the in-memory one byte for byte, including across the
/// record boundaries it cuts at and the escapes that must not be mistaken for them.
#[test]
fn the_streaming_reader_matches_the_in_memory_one() {
    let text = format!(
        "[{}]",
        (0..40)
            .map(|i| format!(
                r#"{{"i":{i},"noise":{{"deep":[{{"noise":"}}\"{{"}}]}},"keep":"a\\","noise":1}}"#
            ))
            .collect::<Vec<_>>()
            .join(",")
    );
    let path = std::env::temp_dir().join("mapx-deflate-stream.json");
    std::fs::write(&path, &text).unwrap();
    let streamed = deflated_file(&path, &["noise"]).unwrap();
    assert_eq!(&*streamed, deflate(&text, &["noise"]));
    assert_eq!(
        format!("{:?}", parse_skipping(&streamed, &["noise"]).unwrap()),
        format!("{:?}", parse_skipping(&text, &["noise"]).unwrap())
    );
    let _ = std::fs::remove_file(&path);
}

/// A *value* that happens to spell the key is not a key — nothing follows it with a colon.
#[test]
fn a_string_value_spelling_the_key_survives() {
    let text = r#"{"which":"noise","noise":{"big":1}}"#;
    let deflated = deflate(text, &["noise"]);
    assert_eq!(parse(&deflated).unwrap().get("which").and_then(Value::string), Some("noise"));
    assert_eq!(deflated, r#"{"which":"noise","noise":0}"#);
}

/// Whitespace between the key and its colon is legal JSON and the probe's writer emits it.
#[test]
fn a_key_separated_from_its_colon_still_matches() {
    assert_eq!(deflate("{\"noise\" : {\"a\":1}, \"b\":2}", &["noise"]), "{\"noise\":0, \"b\":2}");
}

/// An escaped delimiter inside a skipped value must not end it early.
#[test]
fn escapes_inside_a_deflated_value_do_not_end_it() {
    assert_eq!(deflate(r#"{"noise":"a\"}b","c":1}"#, &["noise"]), r#"{"noise":0,"c":1}"#);
}

/// The property the whole optimisation rests on: skipping a key changes nothing else about the
/// document. Compared against a full parse of the same text with the key removed by hand, so the
/// test fails if skipping ever mis-tracks depth and swallows a sibling.
#[test]
fn skipping_a_key_leaves_the_rest_identical() {
    let full = r#"{"a":1,"big":{"x":[1,2,{"y":"}"}],"z":"a\"b"},"b":[3,4],"c":"tail"}"#;
    let without = r#"{"a":1,"b":[3,4],"c":"tail"}"#;
    let skipped = parse_skipping(full, &["big"]).unwrap();
    assert_eq!(format!("{skipped:?}"), format!("{:?}", parse(without).unwrap()));
}

/// A skipped key reads as absent, not as null — the contract callers rely on.
#[test]
fn a_skipped_key_is_absent() {
    let value = parse_skipping(r#"{"keep":1,"drop":{"a":2}}"#, &["drop"]).unwrap();
    assert!(value.get("drop").is_none());
    assert_eq!(value.get("keep").and_then(Value::i64), Some(1));
}

/// The real shape: `prefabAttribute` nested inside array elements, which is where the gigabyte is.
#[test]
fn skipping_reaches_every_depth() {
    let text = r#"{"terrainAnchors":[{"Extents":1.5,"prefabAttribute":{"prefabs":{"1":{"$depth":"x"}}}},
                     {"Extents":2.5,"prefabAttribute":{"prefabs":{}}}]}"#;
    let value = parse_skipping(text, &["prefabAttribute"]).unwrap();
    let anchors = value.get("terrainAnchors").map(Value::array).unwrap();
    assert_eq!(anchors.len(), 2);
    assert_eq!(anchors[0].get("Extents").and_then(Value::f32), Some(1.5));
    assert_eq!(anchors[1].get("Extents").and_then(Value::f32), Some(2.5));
    assert!(anchors[0].get("prefabAttribute").is_none());
}

/// Every scalar kind, because `skip_value` ends a scalar on a delimiter it must not consume.
#[test]
fn scalars_are_skipped_without_eating_the_delimiter() {
    for value in ["1", "-2.5e3", "true", "false", "null", r#""text""#] {
        let text = format!(r#"{{"drop":{value},"keep":7}}"#);
        let parsed = parse_skipping(&text, &["drop"]).unwrap();
        assert_eq!(parsed.get("keep").and_then(Value::i64), Some(7), "after {value}");
        assert!(parsed.get("drop").is_none(), "after {value}");
    }
}

/// A skipped scalar at the end of its object leaves the `}` for the caller.
#[test]
fn a_skipped_trailing_scalar_closes_its_object() {
    let parsed = parse_skipping(r#"{"keep":7,"drop":1}"#, &["drop"]).unwrap();
    assert_eq!(parsed.get("keep").and_then(Value::i64), Some(7));
}

/// A brace inside a string must not move the depth — the classic way a byte scanner desynchronises.
#[test]
fn braces_inside_strings_do_not_move_the_depth() {
    let parsed = parse_skipping(r#"{"drop":{"s":"}}}{{"},"keep":9}"#, &["drop"]).unwrap();
    assert_eq!(parsed.get("keep").and_then(Value::i64), Some(9));
}

#[test]
fn an_empty_skip_list_is_a_plain_parse() {
    let text = r#"{"a":[1,{"b":2}],"c":"d"}"#;
    assert_eq!(
        format!("{:?}", parse_skipping(text, &[]).unwrap()),
        format!("{:?}", parse(text).unwrap())
    );
}

#[test]
fn an_unterminated_skipped_value_is_an_error_not_a_silent_truncation() {
    assert!(parse_skipping(r#"{"drop":{"a":1"#, &["drop"]).is_err());
    assert!(parse_skipping(r#"{"drop":"unterminated"#, &["drop"]).is_err());
}
