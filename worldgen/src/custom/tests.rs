use super::{Context, CustomPlan, PlanError};
use crate::postprocess::{self, Strength};
use crate::runtime::config::WorldConfig;

fn plan(text: &str) -> Result<CustomPlan, PlanError> {
    super::plan(text, &Context::default())
}

fn unsupported(text: &str) -> Vec<String> {
    match plan(text) {
        Err(PlanError::Unsupported(paths)) => paths,
        other => panic!("expected Unsupported, got {other:?}"),
    }
}

#[test]
fn an_empty_or_all_null_config_is_vanilla() {
    for text in [
        "{}",
        r#"{"version": 3, "generateRingRoad": null, "removeRivers": null, "terrainConfiguration": null,
            "largeMonuments": null, "blockedPrefabs": null, "heightmapResolution": null}"#,
        r#"{"removeRivers": false, "generateRingRoad": "NoPreference", "heightmapResolution": "Full",
            "riverWidth": 8, "terrainConfiguration": {"tierConfig": {"enabled": false, "tier0Percentage": 1},
            "islandConfig": {"enabled": false, "intensity": 2}, "biomeAxisAngle": "Default"},
            "largeMonuments": [{"type": "Launch Site", "blocked": false, "amount": null}],
            "underwaterLabsConfiguration": {"minAmount": 1, "maxAmount": 3, "blocked": false, "generate": "NoPreference"}}"#,
    ] {
        let plan = plan(text).unwrap();
        assert_eq!(plan.world_config, WorldConfig::default(), "{text}");
        assert_eq!(plan.world_config_file, WorldConfig::default());
        assert!(plan.post.is_empty() && plan.stage_overrides.is_empty());
    }
}

#[test]
fn class_a_members_map_onto_world_config() {
    let plan = plan(
        r#"{"generateRingRoad": "NotWanted", "generateAboveGroundTrainTracks": "NotWanted",
            "removeSmallPowerLines": true, "removeLargePowerLines": true, "removeCarWrecks": true,
            "removeRivers": true, "removeUndergroundTunnels": true,
            "largeMonuments": [{"type": "Launch Site", "blocked": true}],
            "icebergs": [{"type": "Iceberg 2", "blocked": true}],
            "underwaterLabsConfiguration": {"generate": "NotWanted"},
            "lakesConfiguration": {"blocked": true}, "canyonsConfiguration": {"generate": "NotWanted"},
            "oasesConfiguration": {"generate": "NoPreference"},
            "blockedPrefabs": ["Rock_Formation", {"name": "busstop"}]}"#,
    )
    .unwrap();
    let c = &plan.world_config;
    assert!(!c.main_roads && !c.above_ground_rails && !c.powerlines && !c.rivers);
    assert!(!c.below_ground_rails && !c.underwater_labs);
    assert!(c.side_roads && c.trails);
    assert_eq!(
        c.prefab_blacklist,
        [
            "decor/powerline-pole-climbable/",
            "decor/v3_road_vehicles",
            "monument/xlarge/launch_site_1.prefab",
            "decor/iceberg/iceberg_2.prefab",
            "unique_environment/lake/",
            "unique_environment/canyon/",
            "rock_formation",
            "busstop",
        ]
    );
    assert!(!c.allows("monument/xlarge", "launch_site_1.prefab"));
    assert!(c.allows("unique_environment/oasis", "ue_oasis_a.prefab"));
}

#[test]
fn weights_go_to_the_file_raw_and_to_stages_renormalised() {
    let plan = plan(
        r#"{"terrainConfiguration": {
            "tierConfig": {"enabled": true, "tier0Percentage": 0.01, "tier1Percentage": 0.04, "tier2Percentage": 0.05},
            "biomeConfig": {"enabled": true, "aridPercentage": 0.2, "temperatePercentage": null, "tundraPercentage": 0.2,
                            "arcticPercentage": 0.4, "junglePercentage": 0.5}}}"#,
    )
    .unwrap();
    let file = &plan.world_config_file;
    assert_eq!((file.tier0, file.tier1, file.tier2), (0.01, 0.04, 0.05));
    let c = &plan.world_config;
    assert_eq!([c.tier0.to_bits(), c.tier1.to_bits(), c.tier2.to_bits()], [0x3dcccccc, 0x3ecccccc, 0x3f000000]);
    assert_eq!([c.biome_arid, c.biome_temperate, c.biome_tundra, c.biome_arctic], [0.25, 0.0, 0.25, 0.5]);
    assert_eq!(c.biome_jungle, 0.5);
}

#[test]
fn jungle_river_width_and_lab_spacing_are_statics_and_a_stage_write() {
    let doc = overrides(
        r#"{"riverWidth": 12, "terrainConfiguration": {"biomeConfig": {"enabled": true, "aridPercentage": 1, "junglePercentage": 0.9}},
            "underwaterLabsConfiguration": {"distanceRules": [{"target": "Underwater Lab C", "minDistance": 2500}]}}"#,
    );
    for expected in [
        r#"{"after":"GenerateRiverLayout:Process","set":{"Path.Rivers[].Width":12},"type":"TerrainMeta"}"#,
        r#"{"after":"TerrainMeta:Init","set":{"Config.PercentageBiomeJungle":0.9},"type":"World"}"#,
        r#"{"set":{"MinDistanceSameType":2500},"type":"PlaceMonuments","where":{"ResourceFolder":"monument/underwater_lab"}}"#,
    ] {
        assert!(doc.contains(expected), "missing {expected} in {doc}");
    }
    let other = r#"{"underwaterLabsConfiguration": {"distanceRules": [{"target": "Outpost", "minDistance": 900}]}}"#;
    assert_eq!(unsupported(other), ["/underwaterLabsConfiguration/distanceRules/0"]);
}

#[test]
fn every_unsupported_member_is_named_by_pointer() {
    let paths = unsupported(
        r#"{"riverCount": 4, "generateRingRoad": "Wanted",
            "terrainConfiguration": {"islandConfig": {"enabled": true, "intensity": 3}, "lootAxisAngle": "TopTier2BottomTier0"},
            "largeMonuments": [{"type": "Airfield"}, {"type": "Large God Rock", "blocked": true, "amount": 3,
                "tierPreferences": [{"tierType": "Tier2", "selection": "Wanted"}],
                "flattenTerrain": {"enabled": true}}],
            "underwaterLabsConfiguration": {"minAmount": 1, "maxAmount": 2, "generate": "Wanted"},
            "blockedPrefabs": ["ok", {"name": "rock", "percent": 50}],
            "splatmapResolution": "Half"}"#,
    );
    assert_eq!(
        paths,
        [
            "/riverCount",
            "/terrainConfiguration/islandConfig/enabled",
            "/largeMonuments/1/blocked",
            "/largeMonuments/1/tierPreferences/0/selection",
            "/largeMonuments/1/amount",
            "/largeMonuments/1/flattenTerrain/scope",
            "/underwaterLabsConfiguration/minAmount",
        ]
    );
    assert_eq!(
        PlanError::Unsupported(paths[..2].to_vec()).to_string(),
        "unsupported custom setting: /riverCount, /terrainConfiguration/islandConfig/enabled"
    );
}

#[test]
fn post_ops_adapt_and_their_unsupported_sub_options_are_named() {
    let plan = plan(
        r#"{"largeMonuments": [{"type": "Launch Site",
                "flattenTerrain": {"enabled": true, "distance": 90, "strength": "Strong", "scope": "FromMonument"},
                "nearbyPrefabRules": [{"name": "Rock", "distance": 80}]}],
            "blockedPrefabs": ["busstop", {"name": "Bush", "percent": 40}],
            "heightmapResolution": "Half", "splatmapResolution": "Quarter"}"#,
    )
    .unwrap();
    let ops = super::adapt::ops(&plan.post, 7, &Context::default()).unwrap();
    assert_eq!(ops.seed, 7);
    assert_eq!((ops.remove[0].name.as_str(), ops.remove[0].percent), ("bush", 40));
    let launch = "monument/xlarge/launch_site_1.prefab";
    assert_eq!((ops.thin[0].around.as_str(), ops.thin[0].name.as_str(), ops.thin[0].percent), (launch, "rock", 100));
    assert_eq!((ops.flatten[0].target.as_str(), ops.flatten[0].distance, ops.flatten[0].strength), (launch, 90.0, Strength::Strong));
    assert_eq!((ops.heightmap, ops.splatmap), (postprocess::Resolution::Half, postprocess::Resolution::Quarter));
    assert_eq!(plan.world_config.prefab_blacklist, ["busstop"]);

    let paths = unsupported(
        r#"{"largeMonuments": [{"type": "Large God Rock", "flattenTerrain": {"enabled": true, "scope": "FromMonument"},
                "nearbyPrefabRules": [{"name": "rock", "distance": 5}]},
              {"type": "Airfield", "flattenTerrain": {"enabled": true, "scope": "OutsideNoBuildZone"},
                "nearbyPrefabRules": [{"name": "rock", "distance": 5, "percent": 0},
                                      {"name": "rock", "distance": 5, "children": ["x"]}],
                "customPrefab": {"enabled": true, "id": "abc"}}],
            "blockedPrefabs": [{"name": "rock", "percent": 0}, {"name": "rock", "children": ["x"]}]}"#,
    );
    assert_eq!(
        paths,
        [
            "/largeMonuments/0/type",
            "/largeMonuments/1/nearbyPrefabRules/0/percent",
            "/largeMonuments/1/nearbyPrefabRules/1/children",
            "/largeMonuments/1/flattenTerrain/scope",
            "/largeMonuments/1/customPrefab/id",
            "/blockedPrefabs/0/percent",
            "/blockedPrefabs/1/children",
        ]
    );
}

#[test]
fn a_custom_prefab_id_resolves_to_a_map_in_the_context_dir() {
    let dir = std::env::temp_dir().join(format!("mapx-custom-prefabs-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("outpost-v2.map"), b"").unwrap();
    let ctx = Context { custom_prefabs: Some(dir.clone()) };
    let text = |id: &str| format!(r#"{{"smallMonuments": [{{"type": "Outpost", "customPrefab": {{"enabled": true, "id": "{id}"}}}}]}}"#);
    let plan = super::plan(&text("outpost-v2"), &ctx).unwrap();
    let ops = super::adapt::ops(&plan.post, 0, &ctx).unwrap();
    assert_eq!(ops.custom[0].map, dir.join("outpost-v2.map"));
    assert_eq!(ops.custom[0].target, "monument/medium/compound.prefab");
    for id in ["missing", "../outpost-v2", ".hidden", ""] {
        match super::plan(&text(id), &ctx) {
            Err(PlanError::Unsupported(paths)) => assert_eq!(paths, ["/smallMonuments/0/customPrefab/id"], "{id}"),
            other => panic!("{id}: {other:?}"),
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn malformed_documents_are_invalid_not_unsupported() {
    for (text, says) in [
        (r#"{"volcanoes": true}"#, "/volcanoes is not a CustomMapSettings member"),
        (r#"{"removeRivers": "yes"}"#, "/removeRivers must be true or false"),
        (r#"{"riverCount": 9}"#, "/riverCount must be between 0 and 8"),
        (r#"{"largeMonuments": [{"type": "Castle"}]}"#, "/largeMonuments/0/type must be one of"),
        (r#"{"smallMonuments": [{"type": "Airfield", "desired": true}]}"#, "/smallMonuments/0/desired is not"),
        (r#"{"terrainConfiguration": {"tierConfig": {"enabled": true}}}"#, "needs at least one weight above 0"),
        (r#"{"blockedPrefabs": [""]}"#, "needs a non-empty prefab name"),
        ("[1", ""),
    ] {
        match plan(text) {
            Err(PlanError::Invalid(message)) => assert!(message.contains(says), "{text}: {message}"),
            other => panic!("{text}: expected Invalid, got {other:?}"),
        }
    }
}

#[test]
fn every_type_with_entries_matches_its_own_prefab() {
    for kind in super::prefabs::TYPES {
        for entry in super::prefabs::blocking(kind) {
            assert_eq!(entry.to_lowercase(), *entry, "{kind}: the game tests a lowercased name");
            let config = WorldConfig { prefab_blacklist: vec![entry.to_string()], ..WorldConfig::default() };
            let (folder, file) = entry.trim_end_matches('/').rsplit_once('/').unwrap_or((entry, ""));
            if !file.is_empty() && file.ends_with(".prefab") {
                assert!(!config.allows(folder, file), "{kind}");
            }
        }
    }
}

/// The overrides document `--custom` writes, as JSON — the same text the probe is handed.
fn overrides(text: &str) -> String {
    plan(text).unwrap().stage_overrides.to_value().to_json()
}

#[test]
fn wanted_rings_lower_the_ring_stages_min_world_size() {
    let doc = overrides(r#"{"generateRingRoad": "Wanted", "generateAboveGroundTrainTracks": "Wanted"}"#);
    assert!(doc.contains(r#"{"set":{"MinWorldSize":0},"type":"GenerateRoadRing"}"#), "{doc}");
    assert!(doc.contains(r#"{"set":{"MinWorldSize":0},"type":"GenerateRailRing"}"#), "{doc}");
}

#[test]
fn monument_members_become_prefab_and_stage_writes() {
    let doc = overrides(
        r#"{"largeMonuments": [{"type": "Launch Site", "desired": true},
              {"type": "Airfield", "tierPreferences": [{"tierType": "Tier1", "selection": "NotWanted"}]}],
            "smallMonuments": [{"type": "Satellite Dish", "amount": 3},
              {"type": "Sphere Tank", "distanceRules": [{"target": "Sphere Tank", "minDistance": 300}]},
              {"type": "Gas Station", "spacing": 200}, {"type": "Supermarket", "spacing": 150}],
            "lakesConfiguration": {"generate": "Wanted", "minAmount": 1, "maxAmount": 1}}"#,
    );
    for expected in [
        r#"{"component":"PrefabParameters","path":"monument/xlarge/launch_site_1.prefab","set":{"Priority":"Highest"}}"#,
        r#"{"component":"MonumentInfo","path":"monument/large/airfield_1.prefab","set":{"Tier":5}}"#,
        r#"{"component":"PrefabParameters","path":"monument/small/satellite_dish.prefab","set":{"Count":3}}"#,
        r#"{"set":{"MinDistanceSameType":300},"type":"PlaceMonuments","where":{"ResourceFolder":"monument/xlarge,monument/large,monument/medium,monument/small"}}"#,
        // The lower spacing wins.
        r#"{"set":{"MinDistanceSameType":150},"type":"PlaceMonumentsRoadside","where":{"ResourceFolder":"monument/roadside"}}"#,
        r#"{"set":{"MinWorldSize":0,"TargetCount":1},"type":"PlaceMonuments","where":{"ResourceFolder":"unique_environment/lake"}}"#,
    ] {
        assert!(doc.contains(expected), "missing {expected} in {doc}");
    }
}

#[test]
fn monument_members_without_a_game_field_are_refused() {
    let paths = unsupported(
        r#"{"smallMonuments": [{"type": "Sphere Tank", "distanceRules": [{"target": "Any", "minDistance": 300},
                {"target": "Sphere Tank", "minDistance": 300.5}], "spacing": 100},
              {"type": "Satellite Dish", "distanceRules": [{"target": "Satellite Dish", "minDistance": 200}],
               "tierPreferences": [{"tierType": "Tier0", "selection": "NotWanted"}, {"tierType": "Tier1", "selection": "NotWanted"},
                 {"tierType": "Tier2", "selection": "NotWanted"}]}],
            "icebergs": [{"type": "Iceberg 1", "amount": 2}],
            "oasesConfiguration": {"generate": "Wanted", "minAmount": 1, "maxAmount": 2}}"#,
    );
    assert_eq!(
        paths,
        [
            "/smallMonuments/0/distanceRules/0",
            "/smallMonuments/0/distanceRules/1",
            "/smallMonuments/0/spacing",
            "/smallMonuments/1/tierPreferences/0/selection",
            "/icebergs/0/amount",
            "/oasesConfiguration/minAmount",
        ]
    );
}

#[test]
fn axis_angles_are_statics_and_a_default_loot_follows_the_biome() {
    let doc = overrides(r#"{"terrainConfiguration": {"biomeAxisAngle": "LeftDesertRightSnow"}}"#);
    assert!(doc.contains(r#""set":{"BiomeAxisAngle":90,"LootAxisAngle":180}"#), "{doc}");
    let doc = overrides(r#"{"terrainConfiguration": {"lootAxisAngle": "LeftTier2RightTier0"}}"#);
    assert!(doc.contains(r#""set":{"LootAxisAngle":270}"#), "{doc}");
}
