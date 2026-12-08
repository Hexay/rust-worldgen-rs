use super::{game_name, WorldConfig};

fn bits(values: &[f32]) -> Vec<u32> {
    values.iter().map(|v| v.to_bits()).collect()
}

#[test]
fn loading_vanilla_is_the_identity() {
    let vanilla = WorldConfig::default();
    assert_eq!(vanilla.loaded(), vanilla);
    let loaded = vanilla.loaded();
    assert_eq!(bits(&[loaded.tier0, loaded.tier1, loaded.tier2]), [0x3e99999a, 0x3e99999a, 0x3ecccccd]);
    assert_eq!(
        bits(&[loaded.biome_arid, loaded.biome_temperate, loaded.biome_tundra, loaded.biome_arctic]),
        [0x3ecccccd, 0x3e19999a, 0x3e19999a, 0x3e99999a]
    );
}

/// 0.01 + 0.04 + 0.05 sums to 0x3dcccccd wide and 0x3dcccccc in f32; the quotients differ by an ulp,
/// which is what pins the Mono regime rather than plain f32.
#[test]
fn the_sum_is_wide_and_narrows_once() {
    let raw = WorldConfig { tier0: 0.01, tier1: 0.04, tier2: 0.05, ..WorldConfig::default() };
    let loaded = raw.loaded();
    assert_eq!(bits(&[loaded.tier0, loaded.tier1, loaded.tier2]), [0x3dcccccc, 0x3ecccccc, 0x3f000000]);

    let raw = WorldConfig { tier0: 0.01, tier1: 0.04, tier2: 0.02, ..WorldConfig::default() };
    let loaded = raw.loaded();
    assert_eq!(bits(&[loaded.tier0, loaded.tier1, loaded.tier2]), [0x3e124924, 0x3f124924, 0x3e924924]);
}

#[test]
fn an_all_zero_mix_falls_back_to_tier1_and_temperate() {
    let raw = WorldConfig {
        tier0: 0.0,
        tier1: 0.0,
        tier2: 0.0,
        biome_arid: 0.0,
        biome_temperate: 0.0,
        biome_tundra: 0.0,
        biome_arctic: 0.0,
        biome_jungle: 0.7,
        ..WorldConfig::default()
    };
    let loaded = raw.loaded();
    assert_eq!([loaded.tier0, loaded.tier1, loaded.tier2], [0.0, 1.0, 0.0]);
    assert_eq!([loaded.biome_arid, loaded.biome_temperate, loaded.biome_tundra, loaded.biome_arctic], [0.0, 1.0, 0.0, 0.0]);
    assert_eq!(loaded.biome_jungle, 0.5, "LoadFromWorldConfig never copies jungle");
}

#[test]
fn equal_weights_renormalise_to_thirds() {
    let raw = WorldConfig { tier0: 1.0, tier1: 1.0, tier2: 1.0, ..WorldConfig::default() };
    let loaded = raw.loaded();
    assert_eq!(bits(&[loaded.tier0, loaded.tier1, loaded.tier2]), [0x3eaaaaab; 3]);
}

#[test]
fn the_filter_tests_folder_plus_gameobject_name() {
    assert_eq!(
        game_name("decor/v3_road_vehicles/", "assets/bundled/prefabs/autospawn/decor/v3_road_vehicles/Van_E.prefab"),
        "assets/bundled/prefabs/autospawn/decor/v3_road_vehicles/van_e.prefab"
    );
    assert_eq!(game_name("assets/bundled/prefabs/autospawn/monument/large", "x/y/Airfield_1"), "assets/bundled/prefabs/autospawn/monument/large/airfield_1.prefab");

    let config = WorldConfig { prefab_blacklist: vec!["decor/v3_road_vehicles".into()], ..WorldConfig::default() };
    assert!(!config.allows("decor/v3_road_vehicles_snow", "van_e_snow.prefab"));
    assert!(config.allows("decor/roadside", "busstop.prefab"));
    assert!(WorldConfig::default().allows("anything", "at_all"));
}

#[test]
fn a_whitelist_admits_only_matches_and_the_blacklist_wins() {
    let config = WorldConfig {
        prefab_blacklist: vec!["airfield".into()],
        prefab_whitelist: vec!["monument/large/".into()],
        ..WorldConfig::default()
    };
    assert!(config.allows("monument/large", "trainyard_1.prefab"));
    assert!(!config.allows("monument/large", "airfield_1.prefab"));
    assert!(!config.allows("monument/medium", "junkyard_1.prefab"));
    // Ordinal and case-sensitive against the lowercased name, so an upper-case entry never matches.
    let upper = WorldConfig { prefab_blacklist: vec!["Airfield".into()], ..WorldConfig::default() };
    assert!(upper.allows("monument/large", "Airfield_1.prefab"));
}
