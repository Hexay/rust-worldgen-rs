//! RustMaps `biomePreferences` → `TerrainFilter.Filter.BiomeType`. `ApplyTerrainFilters` rejects a
//! spot when any filter point's dominant biome is outside its mask (`SpawnFilter.GetFactor`), so
//! rewriting every filter's mask is an exact "allow / exclude this biome" — but only on a prefab
//! whose filters all share one mask, which is then widened by Wanted and narrowed by NotWanted.
//! A prefab with no filter, or mixed masks, has no such field and stays refused.
//!
//! Masks are from the 25675327 rules capture (`monuments.json` `terrainFilters`); the stage masks
//! are the `Filter.BiomeType` of the stage that loads the folder (`stages.jsonl`). Offshore is
//! absent: `PlaceMonumentsOffshore` never applies terrain filters.

/// `TerrainBiome.Enum`: Arid 1, Temperate 2, Tundra 4, Arctic 8, Jungle 16.
const ALL: i64 = 31;

const PREFABS: &[(&str, i64)] = &[
    ("monument/harbor/harbor_1.prefab", ALL),
    ("monument/harbor/harbor_2.prefab", ALL),
    ("monument/harbor/ferry_terminal_1.prefab", 7),
    ("monument/fishing_village/fishing_village_a.prefab", ALL),
    ("monument/fishing_village/fishing_village_b.prefab", ALL),
    ("monument/fishing_village/fishing_village_c.prefab", ALL),
    ("monument/military_bases/desert_military_base_a.prefab", 1),
    ("monument/military_bases/desert_military_base_b.prefab", 1),
    ("monument/military_bases/desert_military_base_c.prefab", 1),
    ("monument/military_bases/desert_military_base_d.prefab", 1),
    ("monument/arctic_bases/arctic_research_base_a.prefab", 8),
    ("monument/xlarge/launch_site_1.prefab", ALL),
    ("monument/large/excavator_1.prefab", 1),
    ("monument/large/powerplant_1.prefab", ALL),
    ("monument/large/trainyard_1.prefab", ALL),
    ("monument/medium/apartments_complex_1.prefab", 6),
    ("monument/medium/bandit_town.prefab", 6),
    ("monument/medium/junkyard_1.prefab", 7),
    ("monument/medium/nuclear_missile_silo.prefab", 3),
    ("monument/small/stables_a.prefab", 2),
    ("monument/small/stables_b.prefab", 2),
    ("monument/roadside/radtown_1.prefab", 6),
];

const STAGES: &[(&str, i64)] = &[("monument/fishing_village", 23), ("monument/military_bases", 3), ("monument/arctic_bases", 8)];

/// RustMaps `Biomes` → `TerrainBiome.Enum` bit.
pub fn bit(biome: &str) -> Option<i64> {
    [("Desert", 1), ("Forest", 2), ("Tundra", 4), ("Snow", 8), ("Jungle", 16)].iter().find(|(n, _)| *n == biome).map(|(_, b)| *b)
}

/// The mask to write on `path`'s filters, or `None` when the prefab has no uniform filter mask, a
/// Wanted biome is one its stage's own filter excludes, or no biome would be left.
pub fn mask(path: &str, folder: &str, wanted: i64, not_wanted: i64) -> Option<i64> {
    let base = PREFABS.iter().find(|(p, _)| *p == path)?.1;
    let stage = STAGES.iter().find(|(f, _)| *f == folder).map_or(ALL, |(_, m)| *m);
    let mask = (base | wanted) & !not_wanted;
    (wanted & !stage == 0 && mask != 0).then_some(mask)
}

#[cfg(test)]
mod tests {
    use super::super::{plan, Context, PlanError};

    fn run(text: &str) -> Result<String, Vec<String>> {
        match plan(text, &Context::default()) {
            Ok(plan) => Ok(plan.stage_overrides.to_value().to_json()),
            Err(PlanError::Unsupported(paths)) => Err(paths),
            Err(other) => panic!("{other:?}"),
        }
    }

    #[test]
    fn preferences_rewrite_a_uniform_filter_mask() {
        let doc = run(
            r#"{"harbors": [{"type": "Small Harbor", "biomePreferences": [{"biomeType": "Snow", "selection": "NotWanted"}]}],
                "largeMonuments": [{"type": "Excavator", "biomePreferences": [{"biomeType": "Forest", "selection": "Wanted"}]}]}"#,
        )
        .unwrap();
        for expected in [
            r#"{"component":"TerrainFilter","path":"monument/harbor/harbor_2.prefab","set":{"Filter.BiomeType":23}}"#,
            r#"{"component":"TerrainFilter","path":"monument/large/excavator_1.prefab","set":{"Filter.BiomeType":3}}"#,
        ] {
            assert!(doc.contains(expected), "missing {expected} in {doc}");
        }
    }

    #[test]
    fn preferences_with_no_mask_to_rewrite_are_refused() {
        let paths = run(
            r#"{"largeMonuments": [{"type": "Airfield", "biomePreferences": [{"biomeType": "Snow", "selection": "NotWanted"}]},
                  {"type": "Excavator", "biomePreferences": [{"biomeType": "Desert", "selection": "NotWanted"}]},
                  {"type": "Outpost", "biomePreferences": [{"selection": "NoPreference"}, {"biomeType": "Snow", "selection": "NotWanted"}]}],
                "smallMonuments": [{"type": "Military Base A", "biomePreferences": [{"biomeType": "Snow", "selection": "Wanted"}]}]}"#,
        )
        .unwrap_err();
        assert_eq!(
            paths,
            [
                "/largeMonuments/0/biomePreferences/0/selection",
                "/largeMonuments/1/biomePreferences/0/selection",
                "/largeMonuments/2/biomePreferences/1/selection",
                "/smallMonuments/0/biomePreferences/0/selection",
            ]
        );
    }
}
