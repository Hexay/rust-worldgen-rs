//! RustMaps' monument display names (`MonumentTypes` in its v4 API) and count filters, as prefab
//! path fragments under `assets/bundled/prefabs/autospawn/`.
//!
//! Names are matched against the asset path, so a fragment matches every variant whose path
//! contains it. Mappings marked `?` in docs/guides/SEED-SEARCH.md were read off file names, not
//! checked against a RustMaps listing. A filter may give a fragment (anything with a `/`) instead.

/// `(display name, fragment)`.
const MONUMENTS: &[(&str, &str)] = &[
    ("Launch Site", "monument/xlarge/launch_site"),
    ("Airfield", "monument/large/airfield"),
    ("Excavator", "monument/large/excavator"),
    ("Military Tunnels", "monument/large/military_tunnel"),
    ("Powerplant", "monument/large/powerplant"),
    ("Trainyard", "monument/large/trainyard"),
    ("Water Treatment", "monument/large/water_treatment_plant"),
    ("Apartments Complex", "monument/medium/apartments_complex"),
    ("Bandit Town", "monument/medium/bandit_town"),
    ("Outpost", "monument/medium/compound"),
    ("Junkyard", "monument/medium/junkyard"),
    ("Nuclear Missile Silo", "monument/medium/nuclear_missile_silo"),
    ("Sewer Branch", "monument/medium/radtown_small_3"),
    ("Sulfur Quarry", "monument/small/mining_quarry_a"),
    ("Stone Quarry", "monument/small/mining_quarry_b"),
    ("Hqm Quarry", "monument/small/mining_quarry_c"),
    ("Satellite Dish", "monument/small/satellite_dish"),
    ("Sphere Tank", "monument/small/sphere_tank"),
    ("Ranch", "monument/small/stables_a"),
    ("Large Barn", "monument/small/stables_b"),
    ("Small Harbor", "monument/harbor/harbor_1"),
    ("Large Harbor", "monument/harbor/harbor_2"),
    ("Ferry Terminal", "monument/harbor/ferry_terminal"),
    ("Fishing Village A", "monument/fishing_village/fishing_village_a"),
    ("Fishing Village B", "monument/fishing_village/fishing_village_b"),
    ("Fishing Village C", "monument/fishing_village/fishing_village_c"),
    ("Arctic Research Base A", "monument/arctic_bases/arctic_research_base_a"),
    ("Military Base A", "monument/military_bases/desert_military_base_a"),
    ("Military Base B", "monument/military_bases/desert_military_base_b"),
    ("Military Base C", "monument/military_bases/desert_military_base_c"),
    ("Military Base D", "monument/military_bases/desert_military_base_d"),
    ("Large Oilrig", "monument/offshore/oilrig_1"),
    ("Small Oilrig", "monument/offshore/oilrig_2"),
    ("Lighthouse", "monument/lighthouse/"),
    ("Gas Station", "monument/roadside/gas_station"),
    ("Supermarket", "monument/roadside/supermarket"),
    ("Warehouse", "monument/roadside/warehouse"),
    ("Radtown", "monument/roadside/radtown_1"),
    ("Underwater Lab A", "monument/underwater_lab/underwater_lab_a"),
    ("Underwater Lab B", "monument/underwater_lab/underwater_lab_b"),
    ("Underwater Lab C", "monument/underwater_lab/underwater_lab_c"),
    ("Underwater Lab D", "monument/underwater_lab/underwater_lab_d"),
    ("Ruin A", "monument/jungle_ruins/jungle_ruins_a"),
    ("Ruin B", "monument/jungle_ruins/jungle_ruins_b"),
    ("Ruin C", "monument/jungle_ruins/jungle_ruins_c"),
    ("Ruin D", "monument/jungle_ruins/jungle_ruins_d"),
    ("Ruin E", "monument/jungle_ruins/jungle_ruins_e"),
    ("Ziggurat", "monument/jungle_ruins/jungle_ziggurat"),
    ("Swamp A", "monument/swamp/swamp_a"),
    ("Swamp B", "monument/swamp/swamp_b"),
    ("Swamp C", "monument/swamp/swamp_c"),
    ("Lake A", "unique_environment/lake/ue_lake_a"),
    ("Lake B", "unique_environment/lake/ue_lake_b"),
    ("Lake C", "unique_environment/lake/ue_lake_c"),
    ("Canyon A", "unique_environment/canyon/ue_canyon_a"),
    ("Canyon B", "unique_environment/canyon/ue_canyon_b"),
    ("Canyon C", "unique_environment/canyon/ue_canyon_c"),
    ("Oasis A", "unique_environment/oasis/ue_oasis_a"),
    ("Oasis B", "unique_environment/oasis/ue_oasis_b"),
    ("Oasis C", "unique_environment/oasis/ue_oasis_c"),
    ("Water Well A", "monument/tiny/water_well_a"),
    ("Water Well B", "monument/tiny/water_well_b"),
    ("Water Well C", "monument/tiny/water_well_c"),
    ("Water Well D", "monument/tiny/water_well_d"),
    ("Water Well E", "monument/tiny/water_well_e"),
    ("Ice Lake 1", "monument/ice_lakes/ice_lake_1"),
    ("Ice Lake 2", "monument/ice_lakes/ice_lake_2"),
    ("Ice Lake 3", "monument/ice_lakes/ice_lake_3"),
    ("Ice Lake 4", "monument/ice_lakes/ice_lake_4"),
    ("Mountain 1", "mountain/mountain_1"),
    ("Mountain 2", "mountain/mountain_2"),
    ("Mountain 3", "mountain/mountain_3"),
    ("Mountain 4", "mountain/mountain_4"),
    ("Mountain 5", "mountain/mountain_5"),
    ("Cave Large Hard", "monument/cave/cave_large_hard"),
    ("Cave Large Medium", "monument/cave/cave_large_medium"),
    ("Cave Large Sewers Hard", "monument/cave/cave_large_sewers_hard"),
    ("Cave Medium Easy", "monument/cave/cave_medium_easy"),
    ("Cave Medium Hard", "monument/cave/cave_medium_hard"),
    ("Cave Medium Medium", "monument/cave/cave_medium_medium"),
    ("Cave Small Easy", "monument/cave/cave_small_easy"),
    ("Cave Small Hard", "monument/cave/cave_small_hard"),
    ("Cave Small Medium", "monument/cave/cave_small_medium"),
    ("Tunnel Entrance", "tunnel-entrance/"),
    ("Power Substation Big 1", "power substations/big/power_sub_big_1"),
    ("Power Substation Big 2", "power substations/big/power_sub_big_2"),
    ("Power Substation Small 1", "power substations/small/power_sub_small_1"),
    ("Power Substation Small 2", "power substations/small/power_sub_small_2"),
];

/// The `MapSearchQueryDTO` count filters this port can answer, as `(field, fragment)`.
pub const COUNTS: &[(&str, &str)] = &[
    ("gasStations", "monument/roadside/gas_station"),
    ("supermarkets", "monument/roadside/supermarket"),
    ("warehouses", "monument/roadside/warehouse"),
    ("lighthouses", "monument/lighthouse/"),
    ("caves", "monument/cave/"),
    ("swamps", "monument/swamp/"),
    ("mountains", "mountain/"),
    ("iceLakes", "monument/ice_lakes/"),
    ("waterWells", "monument/tiny/water_well"),
    ("lakes", "unique_environment/lake/"),
    ("canyons", "unique_environment/canyon/"),
    ("oases", "unique_environment/oasis/"),
    ("icebergs", "decor/iceberg/"),
];

/// `MapSearchQueryDTO` fields with no answer here; a filter naming one is refused, not ignored.
pub const UNSUPPORTED: &[&str] = &["monuments", "rivers", "buildableRocks"];

pub const AUTOSPAWN: &str = "assets/bundled/prefabs/autospawn/";

/// A display name's fragment, or `name` itself when it is already a fragment.
pub fn fragment(name: &str) -> Result<String, String> {
    if name.contains('/') {
        return Ok(name.to_lowercase());
    }
    MONUMENTS
        .iter()
        .find(|(display, _)| display.eq_ignore_ascii_case(name))
        .map(|(_, fragment)| fragment.to_string())
        .ok_or_else(|| format!("unknown monument {name:?} — use a RustMaps display name or a prefab path fragment"))
}

/// The display name for an asset path, for reporting what a hit contains.
pub fn display(path: &str) -> Option<&'static str> {
    MONUMENTS.iter().find(|(_, fragment)| path.contains(fragment)).map(|(display, _)| *display)
}

/// RustMaps' biome names in `TerrainBiome` channel order: Arid, Temperate, Tundra, Arctic, Jungle.
pub const BIOMES: [&str; 5] = ["Desert", "Forest", "Tundra", "Snow", "Jungle"];

pub fn biome_channel(name: &str) -> Result<usize, String> {
    BIOMES
        .iter()
        .position(|b| b.eq_ignore_ascii_case(name))
        .ok_or_else(|| format!("unknown biome {name:?} — want one of {BIOMES:?}"))
}
