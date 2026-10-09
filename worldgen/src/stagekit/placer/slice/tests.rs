use super::*;

/// The record slicer has to survive braces and brackets inside strings — the dump's `folder` field
/// is a Windows path and `hierachyName` holds parenthesised coordinates.
#[test]
fn records_containing_slices_top_level_objects() {
    let text = r#"[
      {"name": "a", "folder": "x\\y", "note": "{not a brace}", "rules": [{"k": 1}]},
      {"name": "b", "loadedFrom": "wanted/", "rules": [{"k": 2}, {"k": 3}]},
      {"name": "c"}
    ]"#;
    let sliced = records_containing(text, "\"loadedFrom\": \"wanted/\"");
    let parsed = crate::formats::json::parse(&sliced).expect("slice must be valid json");
    assert_eq!(parsed.array().len(), 1);
    assert_eq!(parsed.array()[0].get("name").and_then(crate::formats::json::Value::string), Some("b"));

    let all = records_containing(text, "\"name\"");
    assert_eq!(crate::formats::json::parse(&all).unwrap().array().len(), 3);
    assert_eq!(crate::formats::json::parse(&records_containing(text, "zzz")).unwrap().array().len(), 0);
}

/// Layout whitespace goes; whitespace inside a string is part of the value and stays. The dumps are
/// pretty-printed and a decor folder's records run to 50 MB, so this is the difference between a
/// cache the size of `%TEMP%` and one four times smaller.
#[test]
fn the_slice_is_minified_but_string_contents_are_not() {
    let text = "[\n  {\n    \"name\": \"a  b\\\"c\",\n    \"n\": [ 1, 2 ]\n  }\n]";
    let sliced = records_containing(text, "\"name\"");
    assert_eq!(sliced, "[{\"name\":\"a  b\\\"c\",\"n\":[1,2]}]");
    let parsed = crate::formats::json::parse(&sliced).unwrap();
    assert_eq!(
        parsed.array()[0].get("name").and_then(crate::formats::json::Value::string),
        Some("a  b\"c")
    );
}

/// The needle is the dump's own spelling, separator included — a re-serialised `"loadedFrom":"x"`
/// would match nothing and every folder would resolve to "captured nowhere".
#[test]
fn the_needle_is_the_dumps_own_spelling() {
    assert_eq!(
        folder_needle("assets/bundled/prefabs/autospawn/monument/offshore/"),
        "\"loadedFrom\": \"assets/bundled/prefabs/autospawn/monument/offshore/\""
    );
}

/// The identity string is what stops a cache entry answering for a different file, and it has to
/// move when *any* of its four parts does. The filename hash is only a bucket.
#[test]
fn the_identity_covers_source_and_needle() {
    let dir = std::env::temp_dir().join(format!("worldgen-slice-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let a = dir.join("a.json");
    let b = dir.join("b.json");
    std::fs::write(&a, "[]").unwrap();
    std::fs::write(&b, "[]").unwrap();

    let one = identity(&a, "x").unwrap();
    assert_eq!(one, identity(&a, "x").unwrap(), "same file, same question, same identity");
    assert_ne!(one, identity(&a, "y").unwrap(), "a different needle is a different entry");
    assert_ne!(one, identity(&b, "x").unwrap(), "a different file is a different entry");

    // Content of a different length is a miss even if the path and the question are unchanged.
    std::fs::write(&a, "[ ]").unwrap();
    assert_ne!(one, identity(&a, "x").unwrap());

    let _ = std::fs::remove_dir_all(&dir);
}

/// A cold, then warm, then invalidated round trip through the real store — the whole point of the
/// cache is that the second process does not read the source, and that a rewritten source is not
/// served from the first one's slice.
#[test]
fn the_cache_round_trips_and_invalidates() {
    let dir = std::env::temp_dir().join(format!("worldgen-slice-rt-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let source = dir.join("dump.json");
    let record = |name: &str, folder: &str| {
        format!("{{\"id\": 1, \"name\": \"{name}\", \"loadedFrom\": \"{folder}\"}}")
    };
    let needle = folder_needle("wanted/");

    std::fs::write(&source, format!("[{},{}]", record("a", "wanted/"), record("b", "other/")))
        .unwrap();
    let cold = records(&source, &needle).unwrap();
    assert_eq!(cold.len(), 1);
    assert_eq!(cold[0].name, "a");

    let warm = records(&source, &needle).unwrap();
    assert_eq!(warm.len(), 1);
    assert_eq!(warm[0].name, "a");

    // A recapture with different content must not be answered from the old slice.
    std::fs::write(&source, format!("[{},{}]", record("c", "wanted/"), record("d", "wanted/")))
        .unwrap();
    let after = records(&source, &needle).unwrap();
    assert_eq!(after.len(), 2, "a rewritten source must miss the cache");

    let _ = std::fs::remove_dir_all(&dir);
}
