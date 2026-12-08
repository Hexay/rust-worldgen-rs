use super::*;
use crate::prefab::terrainmodifier::Kind;

const DUMP: &str = r#"{
  "scope": "*",
  "capped": false,
  "folders": [
    { "folder": "assets/bundled/prefabs/autospawn/decor/powerline", "useProbabilities": true, "useWorldConfig": true,
      "names": ["assets/bundled/prefabs/autospawn/decor/powerline/pole_a.prefab", "assets/bundled/prefabs/autospawn/decor/powerline/pole_a.prefab"] }
  ],
  "prefabs": [
    { "id": 7, "name": "assets/bundled/prefabs/autospawn/decor/powerline/pole_a.prefab", "folder": "assets/bundled/prefabs/autospawn/decor/powerline",
      "localRotation": {"x":0,"y":0,"z":0,"w":1}, "localScale": {"x":1,"y":1,"z":1},
      "parameterCount": 2.0,
      "terrainModifiers": [
        { "$type": "TerrainTopologyAdd", "TopologyType": "Building", "Opacity": 1.0,
          "Radius": 2.0, "Fade": 0.5, "worldPosition": [1.0, 2.0, 3.0] },
        { "$type": "TerrainSplatSet", "SplatType": "Gravel", "Opacity": 0.5,
          "Radius": 4.0, "Fade": 0.0, "worldPosition": [0.0, 0.0, 0.0] }
      ],
      "terrainAnchors": [ { "$type": "TerrainAnchor", "worldPosition": [0.0, 0.0, 0.0] } ],
      "terrainPlacements": [
        { "$type": "Monument", "Radius": 20.0, "Fade": 10.0, "size": [60.0, 600.0, 60.0],
          "extents": [30.0, 300.0, 30.0], "offset": [0.0, 0.0, 0.0],
          "HeightMap": true, "AlphaMap": false, "WaterMap": false,
          "SplatMask": "233", "BiomeMask": "0", "TopologyMask": "-1",
          "heightmap": {"guid": "aa"}, "splatmap0": {"guid": "bb"},
          "splatmap1": {"guid": "cc"}, "alphamap": {"guid": "dd"},
          "biomemap": {"guid": "ee"}, "topologymap": {"guid": "ff"},
          "watermap": {"guid": ""}, "blendmap": {"guid": "gg"},
          "worldPosition": [0.0, 0.0, 0.0], "worldRotation": [0.0, 0.0, 0.0, 1.0] }
      ]
    }
  ]
}"#;

fn parsed() -> AssetRules {
    let root = crate::formats::json::parse(DUMP).expect("fixture parses");
    let mut root = root;
    let prefabs = root.take("prefabs").map(Value::into_array).unwrap()
        .into_iter().map(prefab).collect::<Result<Vec<_>, _>>().expect("prefabs resolve");
    let folders = root.get("folders").map(Value::array).unwrap().iter().map(|entry| FolderListing {
        folder: entry.get("folder").and_then(Value::string).unwrap().to_string(),
        use_probabilities: truthy(entry.get("useProbabilities")),
        names: entry.get("names").map(Value::array).unwrap().iter()
            .filter_map(|n| n.string().map(str::to_string)).collect(),
    }).collect();
    AssetRules { prefabs, folders, capped: false, index: Default::default() }
}

#[test]
fn modifiers_resolve_their_masks_and_transforms() {
    let rules = parsed();
    let prefab = rules.by_id(7).expect("prefab 7");
    let modifiers: Vec<_> = prefab
        .rule("terrainModifiers")
        .iter()
        .map(|m| crate::prefab::terrainmodifier::read_for(std::slice::from_ref(m), &prefab.name).expect("modifier resolves")[0])
        .collect();
    assert_eq!(modifiers.len(), 2);

    match modifiers[0].kind {
        Kind::TopologyAdd(mask) => assert_eq!(mask, 1 << 21, "Building"),
        other => panic!("expected TopologyAdd, got {other:?}"),
    }
    assert_eq!(modifiers[0].fade, 0.5);
    assert_eq!(modifiers[0].world_position.z, 3.0);

    match modifiers[1].kind {
        Kind::SplatSet(id) => assert_eq!(id, 128, "Gravel"),
        other => panic!("expected SplatSet, got {other:?}"),
    }
}

/// A modifier writing a map no stage here claims must fail loudly rather than be dropped: a lost
/// write scores as a wrong answer, not as an unported one.
///
/// Every real subclass is ported (the alpha-map refusal lives in `Maps`), so the guard is pinned
/// against a name the game does not have.
#[test]
fn an_unknown_modifier_subclass_is_refused() {
    let value = crate::formats::json::parse(
        r#"{"$type": "TerrainInvented", "Opacity": 1.0, "Radius": 1.0, "Fade": 0.0}"#,
    )
    .expect("parses");
    let error = crate::prefab::terrainmodifier::read_for(std::slice::from_ref(&value), "some.prefab")
        .expect_err("refused");
    assert!(error.contains("TerrainInvented"), "{error}");
}

/// The rock and cliff folders every decor placer loads carry one on every prefab, so this reading
/// through is the difference between those stages loading at all and erroring at the first prefab.
#[test]
fn a_placement_map_modifier_now_reads_through() {
    let value = crate::formats::json::parse(
        r#"{"$type": "TerrainPlacementBlocked", "Opacity": 1.0, "Radius": 1.0, "Fade": 0.0}"#,
    )
    .expect("parses");
    let read = crate::prefab::terrainmodifier::read_for(std::slice::from_ref(&value), "some.prefab")
        .expect("ported");
    assert_eq!(read.len(), 1);
    assert_eq!(read[0].kind, crate::prefab::terrainmodifier::Kind::PlacementBlocked);
}

/// A folder that lists the same prefab twice is two slots in the array `GetRandom` indexes, not
/// one — dedup here would change the RNG stream.
#[test]
fn a_folder_listing_keeps_its_multiplicity_and_order() {
    let rules = parsed();
    let loaded = rules.folder("assets/bundled/prefabs/autospawn/decor/powerline/", true).expect("listing resolves");
    assert_eq!(loaded.len(), 2);
    assert_eq!(loaded[0].id, 7);
    assert_eq!(loaded[1].id, 7);
}

#[test]
fn a_missing_folder_is_an_error_not_an_empty_array() {
    let rules = parsed();
    assert!(rules.folder("decor/busstop", true).is_err());
}

/// Rules the port does not evaluate yet stay visible as raw records.
#[test]
fn unported_gates_are_kept_as_data() {
    let rules = parsed();
    assert_eq!(rules.by_id(7).unwrap().rule("terrainAnchors").len(), 1);
    assert_eq!(rules.by_id(7).unwrap().rule("terrainFilters").len(), 0);
}

/// A `TerrainPlacement` is a write, not a gate — a stage that evaluates it gets it parsed, and one
/// that does not is refused rather than quietly losing the stamp.
#[test]
fn a_placement_is_loaded_only_by_a_stage_that_evaluates_it() {
    let rules = parsed();
    let evaluated = ["terrainAnchors", "decorComponents", "terrainPlacements"];
    let loaded = super::load_folder(&rules, "assets/bundled/prefabs/autospawn/decor/powerline", true, &evaluated, &Default::default()).expect("loads");
    assert_eq!(loaded[0].placements.len(), 1);

    let error = match super::load_folder(&rules, "assets/bundled/prefabs/autospawn/decor/powerline", true, &["terrainAnchors"], &Default::default()) {
        Err(e) => e,
        Ok(_) => panic!("expected a refusal without terrainPlacements in the evaluated set"),
    };
    assert!(error.contains("terrainPlacements"), "{error}");
}

/// Siblings of the trace's own build merge first, ahead of an alphabetically earlier one of another
/// build. Synthetic: `a` (another build) sorts first and must lose to `b` (the trace's build); the 288 trace is the
/// control and must still resolve to `a`, or this asserts nothing about ordering.
#[test]
fn a_trace_merges_its_own_builds_asset_rules_first() {
    let root = std::env::temp_dir().join("mapx-assetrules-samebuild");
    let _ = std::fs::remove_dir_all(&root);
    let write = |path: std::path::PathBuf, body: &str| {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, body).unwrap();
    };
    let world = |procgen: u32| {
        format!(r#"{{"seed":1,"salt":1,"size":1000,"seedIdentifier":"abc_{procgen}_run"}}"#)
    };
    let one_modifier = DUMP.replace(
        r#",
        { "$type": "TerrainSplatSet", "SplatType": "Gravel", "Opacity": 0.5,
          "Radius": 4.0, "Fade": 0.0, "worldPosition": [0.0, 0.0, 0.0] }"#,
        "",
    );
    assert_ne!(one_modifier, DUMP, "the fixture edit must apply");
    write(root.join("a/world.json"), &world(288));
    write(root.join("a/assetrules.json"), &one_modifier);
    write(root.join("b/world.json"), &world(289));
    write(root.join("b/assetrules.json"), DUMP);
    write(root.join("t289/world.json"), &world(289));
    write(root.join("t288/world.json"), &world(288));

    let count = |trace: &str| {
        let rules = super::locate(&root.join(trace), None).expect("asset rules resolve");
        let name = "assets/bundled/prefabs/autospawn/decor/powerline/pole_a.prefab";
        rules.by_name(name).map(|p| p.rule("terrainModifiers").len()).expect("prefab in the dump")
    };
    assert_eq!(count("t289"), 2);
    assert_eq!(count("t288"), 1);
    let _ = std::fs::remove_dir_all(&root);
}

/// The load list is not the write list: `AlphaMap` is false and `BiomeMask` is 0, so alpha and
/// biome are neither written nor loaded — but `blendmap` is loaded without being a layer at all,
/// because a Monument's ApplyHeight reads it in place of the radial falloff.
#[test]
fn the_placement_load_list_is_what_apply_will_read() {
    let rules = parsed();
    let evaluated = ["terrainAnchors", "decorComponents", "terrainPlacements"];
    let loaded = super::load_folder(&rules, "assets/bundled/prefabs/autospawn/decor/powerline", true, &evaluated, &Default::default()).expect("loads");
    let placement = &loaded[0].placements[0];

    assert_eq!(placement.writes(), vec!["heightmap", "splatmap", "topologymap"]);
    let slots: Vec<&str> = placement.required_guids().into_iter().map(|(slot, _)| slot).collect();
    assert_eq!(slots, vec!["heightmap", "splatmap0", "splatmap1", "topologymap", "blendmap"]);
}
