use super::*;

fn dir(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("mapx-runstate-{name}"));
    let _ = std::fs::remove_dir_all(&path);
    path
}

fn write(path: &Path, body: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, body).unwrap();
}

fn world(seed: i64, size: i64, run: &str) -> String {
    format!(r#"{{"seed":{seed},"salt":1,"size":{size},"seedIdentifier":"abc_287_{run}"}}"#)
}

/// Two captures of the same world differ only in the run name the probe stamped into
/// `seedIdentifier`, so that part cannot be in the key — and everything else must be.
#[test]
fn the_vintage_key_ignores_the_run_name_and_nothing_else() {
    let root = dir("vintage");
    write(&root.join("a/world.json"), &world(12345, 1000, "mapx-1000-12345-20260901"));
    write(&root.join("b/world.json"), &world(12345, 1000, "mapx-1000-12345-20260902"));
    write(&root.join("c/world.json"), &world(4242, 1000, "mapx-1000-4242-20260902"));

    assert_eq!(vintage(&root.join("a")).unwrap(), vintage(&root.join("b")).unwrap());
    assert_ne!(vintage(&root.join("a")).unwrap(), vintage(&root.join("c")).unwrap());
    let _ = std::fs::remove_dir_all(&root);
}

/// A build change is a different world even at the same seed — the whole reason the identifier is
/// in the key rather than just seed/salt/size.
#[test]
fn a_different_build_is_a_different_world() {
    let root = dir("build");
    write(&root.join("a/world.json"), &world(12345, 1000, "run"));
    write(
        &root.join("b/world.json"),
        r#"{"seed":12345,"salt":1,"size":1000,"seedIdentifier":"abc_286_run"}"#,
    );
    assert_ne!(vintage(&root.join("a")).unwrap(), vintage(&root.join("b")).unwrap());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_custom_capture_is_its_own_world() {
    let root = dir("custom");
    let custom = |config: &str| {
        format!(r#"{{"seed":12345,"salt":1,"size":1000,"seedIdentifier":"abc_287_run","config":{config},"overrides":null,"custom":true}}"#)
    };
    write(&root.join("vanilla/world.json"), &world(12345, 1000, "run"));
    write(&root.join("a/world.json"), &custom(r#"{"Rivers":false}"#));
    write(&root.join("b/world.json"), &custom(r#"{"Rivers":false}"#));
    write(&root.join("c/world.json"), &custom(r#"{"Rivers":true}"#));
    let v = |name: &str| vintage(&root.join(name)).unwrap();
    assert_ne!(v("vanilla"), v("a"));
    assert_eq!(v("a"), v("b"));
    assert_ne!(v("a"), v("c"));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn asset_dumps_of_the_traces_procgen_sort_first_and_keep_name_order() {
    let root = dir("samebuild");
    let ident = |procgen: u32| format!(r#"{{"seed":1,"salt":1,"size":1000,"seedIdentifier":"abc_{procgen}_run"}}"#);
    write(&root.join("trace/world.json"), &ident(287));
    write(&root.join("a/world.json"), &ident(288));
    write(&root.join("b/world.json"), &ident(287));
    write(&root.join("c/world.json"), &ident(287));
    let mut dumps: Vec<PathBuf> =
        ["a", "b", "c", "d"].iter().map(|n| root.join(n).join("assetrules.json")).collect();
    same_build_first(&root.join("trace"), &mut dumps);
    let names: Vec<_> = dumps.iter().map(|d| name(d.parent().unwrap())).collect();
    assert_eq!(names, ["b", "c", "a", "d"]);

    // Unknown procgen: sort order stands.
    let mut dumps2 = dumps.clone();
    dumps2.sort();
    same_build_first(&root.join("nowhere"), &mut dumps2);
    assert_eq!(dumps2.iter().map(|d| name(d.parent().unwrap())).collect::<Vec<_>>(), ["a", "b", "c", "d"]);
    let _ = std::fs::remove_dir_all(&root);
}

/// The whole point of the key: run state from another seed is plausible-looking garbage, and taking
/// the first sibling that has the file — which is right for asset state — would use it.
#[test]
fn same_world_refuses_a_sibling_from_another_world() {
    let root = dir("locate");
    write(&root.join("want/world.json"), &world(12345, 1000, "run-a"));
    // Sorts first, so a first-match search would take it.
    write(&root.join("aaa-other/world.json"), &world(4242, 1000, "run-b"));
    write(&root.join("aaa-other/dungeon.json"), "[]");

    let error = same_world(&root.join("want"), "dungeon.json").unwrap_err();
    assert!(error.contains("aaa-other is seed 4242"), "{error}");

    write(&root.join("zzz-same/world.json"), &world(12345, 1000, "run-c"));
    write(&root.join("zzz-same/dungeon.json"), "[]");
    assert_eq!(
        same_world(&root.join("want"), "dungeon.json").unwrap(),
        root.join("zzz-same")
    );
    let _ = std::fs::remove_dir_all(&root);
}

/// Having the file is not answering with it. The oldest capture of a seed carries a `dungeon.json`
/// with no grid record and a `dungeonrules.json` with no links.
#[test]
fn a_candidate_that_does_not_answer_is_skipped() {
    let root = dir("answer");
    write(&root.join("want/world.json"), &world(12345, 1000, "run-a"));
    write(&root.join("aaa-old/world.json"), &world(12345, 1000, "run-b"));
    write(&root.join("aaa-old/dungeon.json"), r#"[{"class":"GenerateDungeonBase"}]"#);
    write(&root.join("zzz-new/world.json"), &world(12345, 1000, "run-c"));
    write(&root.join("zzz-new/dungeon.json"), r#"[{"class":"GenerateDungeonGrid"}]"#);

    let has_grid = |path: &Path| answers_with(path, "\"GenerateDungeonGrid\"");
    assert_eq!(
        same_world_where(&root.join("want"), "dungeon.json", has_grid).unwrap(),
        root.join("zzz-new")
    );

    // Same search, nothing that answers: the error has to say that rather than "not found".
    let error =
        same_world_where(&root.join("want"), "dungeon.json", |p| answers_with(p, "\"Nope\""))
            .unwrap_err();
    assert!(error.contains("does not answer"), "{error}");
    let _ = std::fs::remove_dir_all(&root);
}

/// An asset dump is picked on completeness alone — the prefab library does not vary with the world,
/// so a `4242` capture's copy is as good as a `12345` one's.
#[test]
fn an_asset_dump_ignores_the_world_but_not_the_fields() {
    let root = dir("asset");
    write(&root.join("want/world.json"), &world(12345, 1000, "run-a"));
    write(&root.join("aaa-old/rules.json"), r#"{"prefabs":[]}"#);
    write(&root.join("zzz-other/world.json"), &world(4242, 4500, "run-c"));
    write(&root.join("zzz-other/rules.json"), r#"{"prefabs":[{"gridLinkChild":{}}]}"#);

    let found = asset_dump_where(&root.join("want"), "rules.json", |path| {
        answers_with(path, "\"gridLinkChild\"")
    })
    .unwrap();
    assert_eq!(found, root.join("zzz-other"));
    let _ = std::fs::remove_dir_all(&root);
}

/// `-0.04` is an ordinary negative number, and most captures on disk contain one — so a
/// substring test calls every pre-converter capture able to record the sign of a zero, which is the
/// opposite of the truth.
#[test]
fn a_negative_zero_is_a_token_not_a_substring() {
    let root = dir("negzero");
    write(&root.join("old.json"), r#"{"x":0.0,"y":-0.04,"z":1.0,"w":-0.5}"#);
    write(&root.join("new.json"), r#"{"x":-0.0,"y":-0.04,"z":1.0}"#);
    // A negative zero at the very end of the file, where there is no lookahead byte.
    write(&root.join("edge.json"), r#"[-0.0"#);

    assert!(!records_negative_zero(&root.join("old.json")));
    assert!(records_negative_zero(&root.join("new.json")));
    assert!(records_negative_zero(&root.join("edge.json")));
    let _ = std::fs::remove_dir_all(&root);
}

/// The one bug in a chunked scan that fails silently: a marker split across two reads.
#[test]
fn a_marker_straddling_a_read_boundary_is_still_found() {
    let root = dir("straddle");
    let marker = "\"maxCountIdentifier\"";
    // Land the marker across the 4 MiB read boundary, a byte at a time.
    for split in [1, marker.len() / 2, marker.len() - 1] {
        let mut body = "x".repeat((4 << 20) - split);
        body.push_str(marker);
        body.push_str(&"y".repeat(1024));
        let path = root.join(format!("f{split}.json"));
        write(&path, &body);
        assert!(answers_with(&path, marker), "split {split}");
        assert!(!answers_with(&path, "\"absent\""), "split {split}");
    }

    // Same boundary, but for the token form, whose lookahead byte can straddle it too.
    let mut body = "x".repeat((4 << 20) - 3);
    body.push_str("-0.04");
    let path = root.join("token.json");
    write(&path, &body);
    assert!(!records_negative_zero(&path), "-0.04 across the boundary is not a negative zero");
    let _ = std::fs::remove_dir_all(&root);
}

/// A trace that has the file needs no key to use it — it is by construction the right world, and
/// `traceaudit`'s synthetic fixtures have no parseable `world.json` at all.
#[test]
fn same_world_prefers_the_local_file_and_asks_it_no_questions() {
    let root = dir("local");
    write(&root.join("t/world.json"), "{}");
    write(&root.join("t/dungeon.json"), "[]");
    let found = same_world(&root.join("t"), "dungeon.json").unwrap();
    assert_eq!(found, root.join("t"));
    assert!(borrowed_note(&root.join("t"), &found, "dungeon.json").is_none());
    let _ = std::fs::remove_dir_all(&root);
}

/// The head read must name the same world as the whole-file parse, on every capture in the corpus.
#[test]
#[cfg_attr(not(traces), ignore = "needs MAPX_TRACES")]
fn the_head_read_agrees_with_the_full_parse_across_the_corpus() {
    let traces = crate::testkit::traces();
    let (mut compared, mut from_head) = (0, 0);
    for entry in std::fs::read_dir(traces).unwrap().flatten() {
        let path = entry.path().join("world.json");
        let Ok(text) = std::fs::read_to_string(&path) else { continue };
        let Ok(root) = json::parse_skipping(&text, &["spawnTimings"]) else { continue };
        let full = vintage_from(&path, &root);
        if let Some(head) = head_before_spawn_timings(&path).and_then(|h| vintage_from(&path, &h).ok()) {
            assert_eq!(Ok(head), full, "{}", path.display());
            from_head += 1;
        }
        compared += 1;
    }
    println!("VINTAGE {from_head} of {compared} world.json answered from the head");
    assert!(from_head > 0);
}
