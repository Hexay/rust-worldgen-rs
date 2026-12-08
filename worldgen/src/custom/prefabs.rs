//! RustMaps monument types and the `PrefabBlacklist` entries that block each one.
//!
//! Every entry is a `<folder>/<name>.prefab` tail taken from the 25675327 rules capture's folder
//! listings, so it matches exactly the one prefab `FindPrefabNames` tests (see
//! `runtime::config::game_name`). An empty list means no prefab is known for the type — the god
//! rocks are in no captured folder, and the tunnel transitions load through the dungeon grid, which
//! the blacklist never filters — and blocking it is reported as unsupported rather than guessed.
//! The two harbors are told apart by `MonumentInfo.Bounds`: `harbor_1` 280 m, `harbor_2` 200 m.

const TABLE: &[(&str, &[&str])] = &[
    ("Gas Station", &["monument/roadside/gas_station_1.prefab"]),
    ("Supermarket", &["monument/roadside/supermarket_1.prefab"]),
    ("Warehouse", &["monument/roadside/warehouse.prefab"]),
    ("Lighthouse", &["monument/lighthouse/lighthouse.prefab"]),
    ("Small Harbor", &["monument/harbor/harbor_2.prefab"]),
    ("Large Harbor", &["monument/harbor/harbor_1.prefab"]),
    ("Airfield", &["monument/large/airfield_1.prefab"]),
    ("Junkyard", &["monument/medium/junkyard_1.prefab"]),
    ("Launch Site", &["monument/xlarge/launch_site_1.prefab"]),
    ("Military Tunnels", &["monument/large/military_tunnel_1.prefab"]),
    ("Powerplant", &["monument/large/powerplant_1.prefab"]),
    ("Trainyard", &["monument/large/trainyard_1.prefab"]),
    ("Water Treatment", &["monument/large/water_treatment_plant_1.prefab"]),
    ("Sphere Tank", &["monument/small/sphere_tank.prefab"]),
    ("Bandit Town", &["monument/medium/bandit_town.prefab"]),
    ("Sewer Branch", &["monument/medium/radtown_small_3.prefab"]),
    ("Satellite Dish", &["monument/small/satellite_dish.prefab"]),
    ("Outpost", &["monument/medium/compound.prefab"]),
    ("Excavator", &["monument/large/excavator_1.prefab"]),
    ("Sulfur Quarry", &["monument/small/mining_quarry_a.prefab"]),
    ("Stone Quarry", &["monument/small/mining_quarry_b.prefab"]),
    ("Hqm Quarry", &["monument/small/mining_quarry_c.prefab"]),
    ("Large Oilrig", &["monument/offshore/oilrig_1.prefab"]),
    ("Small Oilrig", &["monument/offshore/oilrig_2.prefab"]),
    ("Fishing Village A", &["monument/fishing_village/fishing_village_a.prefab"]),
    ("Fishing Village B", &["monument/fishing_village/fishing_village_b.prefab"]),
    ("Fishing Village C", &["monument/fishing_village/fishing_village_c.prefab"]),
    ("Water Well A", &["monument/tiny/water_well_a.prefab"]),
    ("Water Well B", &["monument/tiny/water_well_b.prefab"]),
    ("Water Well C", &["monument/tiny/water_well_c.prefab"]),
    ("Water Well D", &["monument/tiny/water_well_d.prefab"]),
    ("Water Well E", &["monument/tiny/water_well_e.prefab"]),
    ("Mountain 1", &["mountain/mountain_1.prefab"]),
    ("Mountain 2", &["mountain/mountain_2.prefab"]),
    ("Mountain 3", &["mountain/mountain_3.prefab"]),
    ("Mountain 4", &["mountain/mountain_4.prefab"]),
    ("Mountain 5", &["mountain/mountain_5.prefab"]),
    ("Swamp A", &["monument/swamp/swamp_a.prefab"]),
    ("Swamp B", &["monument/swamp/swamp_b.prefab"]),
    ("Swamp C", &["monument/swamp/swamp_c.prefab"]),
    ("Ice Lake 1", &["monument/ice_lakes/ice_lake_1.prefab"]),
    ("Ice Lake 2", &["monument/ice_lakes/ice_lake_2.prefab"]),
    ("Ice Lake 3", &["monument/ice_lakes/ice_lake_3.prefab"]),
    ("Ice Lake 4", &["monument/ice_lakes/ice_lake_4.prefab"]),
    ("Cave Large Hard", &["monument/cave/cave_large_hard.prefab"]),
    ("Cave Large Medium", &["monument/cave/cave_large_medium.prefab"]),
    ("Cave Large Sewers Hard", &["monument/cave/cave_large_sewers_hard.prefab"]),
    ("Cave Medium Easy", &["monument/cave/cave_medium_easy.prefab"]),
    ("Cave Medium Hard", &["monument/cave/cave_medium_hard.prefab"]),
    ("Cave Medium Medium", &["monument/cave/cave_medium_medium.prefab"]),
    ("Cave Small Easy", &["monument/cave/cave_small_easy.prefab"]),
    ("Cave Small Hard", &["monument/cave/cave_small_hard.prefab"]),
    ("Cave Small Medium", &["monument/cave/cave_small_medium.prefab"]),
    ("Iceberg 1", &["decor/iceberg/iceberg_1.prefab"]),
    ("Iceberg 2", &["decor/iceberg/iceberg_2.prefab"]),
    ("Iceberg 3", &["decor/iceberg/iceberg_3.prefab"]),
    ("Iceberg 4", &["decor/iceberg/iceberg_4.prefab"]),
    ("Iceberg 5", &["decor/iceberg/iceberg_5.prefab"]),
    ("Powerline A", &["decor/powerline/powerline_a.prefab"]),
    ("Powerline B", &["decor/powerline/powerline_b.prefab"]),
    ("Powerline C", &["decor/powerline/powerline_c.prefab"]),
    ("Powerline D", &["decor/powerline/powerline_d.prefab"]),
    ("Power Substation Small 1", &["power substations/small/power_sub_small_1.prefab"]),
    ("Power Substation Small 2", &["power substations/small/power_sub_small_2.prefab"]),
    ("Power Substation Big 2", &["power substations/big/power_sub_big_2.prefab"]),
    ("Power Substation Big 1", &["power substations/big/power_sub_big_1.prefab"]),
    ("Ranch", &["monument/small/stables_a.prefab"]),
    ("Large Barn", &["monument/small/stables_b.prefab"]),
    ("Tunnel Entrance", &["tunnel-entrance/"]),
    ("Underwater Lab A", &["monument/underwater_lab/underwater_lab_a.prefab"]),
    ("Underwater Lab B", &["monument/underwater_lab/underwater_lab_b.prefab"]),
    ("Underwater Lab C", &["monument/underwater_lab/underwater_lab_c.prefab"]),
    ("Underwater Lab D", &["monument/underwater_lab/underwater_lab_d.prefab"]),
    ("Military Base A", &["monument/military_bases/desert_military_base_a.prefab"]),
    ("Military Base B", &["monument/military_bases/desert_military_base_b.prefab"]),
    ("Military Base C", &["monument/military_bases/desert_military_base_c.prefab"]),
    ("Military Base D", &["monument/military_bases/desert_military_base_d.prefab"]),
    ("Arctic Research Base A", &["monument/arctic_bases/arctic_research_base_a.prefab"]),
    ("Nuclear Missile Silo", &["monument/medium/nuclear_missile_silo.prefab"]),
    ("Ferry Terminal", &["monument/harbor/ferry_terminal_1.prefab"]),
    ("Tunnel Entrance Transition", &[]),
    ("Large God Rock", &[]),
    ("Medium God Rock", &[]),
    ("Tiny God Rock", &[]),
    ("3 Wall Rock", &[]),
    ("Anvil Rock", &[]),
    ("Radtown", &["monument/roadside/radtown_1.prefab"]),
    ("Lake A", &["unique_environment/lake/ue_lake_a.prefab"]),
    ("Lake B", &["unique_environment/lake/ue_lake_b.prefab"]),
    ("Lake C", &["unique_environment/lake/ue_lake_c.prefab"]),
    ("Canyon A", &["unique_environment/canyon/ue_canyon_a.prefab"]),
    ("Canyon B", &["unique_environment/canyon/ue_canyon_b.prefab"]),
    ("Canyon C", &["unique_environment/canyon/ue_canyon_c.prefab"]),
    ("Oasis A", &["unique_environment/oasis/ue_oasis_a.prefab"]),
    ("Oasis B", &["unique_environment/oasis/ue_oasis_b.prefab"]),
    ("Oasis C", &["unique_environment/oasis/ue_oasis_c.prefab"]),
    ("Ruin A", &["monument/jungle_ruins/jungle_ruins_a.prefab"]),
    ("Ruin B", &["monument/jungle_ruins/jungle_ruins_b.prefab"]),
    ("Ruin C", &["monument/jungle_ruins/jungle_ruins_c.prefab"]),
    ("Ruin D", &["monument/jungle_ruins/jungle_ruins_d.prefab"]),
    ("Ruin E", &["monument/jungle_ruins/jungle_ruins_e.prefab"]),
    ("Ziggurat", &["monument/jungle_ruins/jungle_ziggurat_a.prefab"]),
    ("Apartments Complex", &["monument/medium/apartments_complex_1.prefab"]),
    ("?", &[]),
];

/// Every `MonumentTypes` enum value, in schema order.
pub const TYPES: [&str; TABLE.len()] = {
    let mut names = [""; TABLE.len()];
    let mut i = 0;
    while i < TABLE.len() {
        names[i] = TABLE[i].0;
        i += 1;
    }
    names
};

/// The blacklist entries that block `kind`; empty when no prefab is known for it.
pub fn blocking(kind: &str) -> &'static [&'static str] {
    TABLE.iter().find(|(name, _)| *name == kind).map_or(&[], |(_, entries)| entries)
}
