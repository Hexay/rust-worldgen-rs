//! `CustomMapSettings` → [`CustomPlan`], in one pass that also lists every set member it could not
//! honour. One pass on purpose: a member is either mapped here or reported here, so the validator
//! and the generator cannot disagree about what is supported.
//!
//! "Set" means set away from vanilla: `null`, `false`, `NoPreference`, `Default`, `Full`, an empty
//! list and a disabled section are all vanilla and never reported.

use crate::runtime::config::WorldConfig;

use super::adapt::{self, Converted, Unsupported};
use super::overrides::Writes;
use super::post::{PostOps, Resolution, IMPLEMENTED};
use super::read::pointer;
use super::schema::{CustomMapSettings, GROUPS};
use super::{Context, CustomPlan};

mod entry;

pub struct Translation {
    pub plan: CustomPlan,
    /// JSON pointers, in document order.
    pub unsupported: Vec<String>,
}

/// The vanilla river width: `GenerateRiverLayout`'s literal `pathList.Width = 8f`.
const VANILLA_RIVER_WIDTH: f64 = 8.0;

/// Folders whose whole content is one RustMaps feature. A trailing `/` keeps a folder from
/// matching its longer-named siblings (`decor/powerline/` vs `decor/powerline-pole-climbable/`).
const SMALL_POWER_LINES: &str = "decor/powerline-pole-climbable/";
/// No trailing `/`: the `_snow` variant folder is meant to match too.
const CAR_WRECKS: &str = "decor/v3_road_vehicles";
const LAKES: &str = "unique_environment/lake/";
const OASES: &str = "unique_environment/oasis/";
const CANYONS: &str = "unique_environment/canyon/";

pub fn translate(settings: &CustomMapSettings, ctx: &Context) -> Translation {
    let mut t = Translator {
        raw: WorldConfig::default(),
        writes: Writes::default(),
        post: PostOps::default(),
        unsupported: Vec::new(),
        ctx,
    };
    t.top(settings);
    let raw = t.raw;
    Translation {
        plan: CustomPlan { world_config: raw.loaded(), world_config_file: raw, stage_overrides: t.writes.finish(), post: t.post },
        unsupported: t.unsupported,
    }
}

struct Translator<'a> {
    raw: WorldConfig,
    writes: Writes,
    post: PostOps,
    unsupported: Vec<String>,
    ctx: &'a Context,
}

impl Translator<'_> {
    fn reject(&mut self, at: &str, when: bool) {
        // Several post-ops on one monument can each blame its `type`.
        if when && !self.unsupported.iter().any(|seen| seen == at) {
            self.unsupported.push(at.to_string());
        }
    }

    /// A class C member: carried in `post`, and reported until `postprocess` implements its kind.
    fn post_op(&mut self, at: &str, implemented: bool) -> bool {
        self.reject(at, !implemented);
        implemented
    }

    /// An implemented kind's sub-option the adapter cannot honour, under the op's object `op_at`.
    fn adapted<T>(&mut self, op_at: &str, type_at: &str, converted: Converted<T>) {
        match converted {
            Ok(_) => {}
            Err(Unsupported::Member(member)) => self.reject(&pointer(op_at, member), true),
            Err(Unsupported::Type) => self.reject(type_at, true),
        }
    }

    fn block(&mut self, entry: &str) {
        self.raw.prefab_blacklist.push(entry.to_string());
    }

    fn top(&mut self, s: &CustomMapSettings) {
        fn selection(value: &Option<String>) -> &str {
            value.as_deref().unwrap_or("NoPreference")
        }
        // NotWanted is the game's own switch; Wanted lowers the stage's MinWorldSize, a stage override.
        for (at, value, kind) in [
            ("/generateRingRoad", &s.generate_ring_road, "GenerateRoadRing"),
            ("/generateAboveGroundTrainTracks", &s.generate_above_ground_train_tracks, "GenerateRailRing"),
        ] {
            match selection(value) {
                "NotWanted" if kind == "GenerateRoadRing" => self.raw.main_roads = false,
                "NotWanted" => self.raw.above_ground_rails = false,
                "Wanted" => {
                    let forced = self.writes.force(kind, None);
                    self.reject(at, forced.is_err());
                }
                _ => {}
            }
        }
        if s.remove_small_power_lines {
            self.block(SMALL_POWER_LINES);
        }
        // The switch rather than a `decor/powerline/` blacklist: no layout, no topology, no towers.
        if s.remove_large_power_lines {
            self.raw.powerlines = false;
        }
        if s.remove_car_wrecks {
            self.block(CAR_WRECKS);
        }
        if s.remove_rivers {
            self.raw.rivers = false;
        }
        if s.remove_underground_tunnels {
            self.raw.below_ground_rails = false;
        }
        self.reject("/riverCount", s.river_count.is_some());
        if let Some(width) = s.river_width.filter(|w| *w != VANILLA_RIVER_WIDTH && !s.remove_rivers) {
            self.writes.river_width(width);
        }
        self.reject("/riverMaxLength", s.river_max_length.is_some());
        self.reject("/allowBuildingOnRoads", s.allow_building_on_roads);
        self.reject("/modifyTiers", s.modify_tiers);
        self.reject("/trySpawningOutpostInCenter", s.try_spawning_outpost_in_center);
        self.reject("/embedCargoShipPath", s.embed_cargo_ship_path);
        self.reject("/fileName", s.file_name);
        self.reject("/webhook/enabled", s.webhook.as_ref().is_some_and(|w| w.enabled));
        self.terrain(s);
        for ((group, _), entries) in GROUPS.iter().zip(&s.monuments) {
            for (i, entry) in entries.iter().enumerate() {
                self.monument(&pointer(&format!("/{group}"), &i.to_string()), entry);
            }
        }
        self.labs(s);
        self.blocked_prefabs(s);
        for (key, value, slot) in [
            ("/heightmapResolution", &s.heightmap_resolution, 0),
            ("/splatmapResolution", &s.splatmap_resolution, 1),
        ] {
            let resolution = value.as_deref().and_then(Resolution::parse).unwrap_or_default();
            if resolution != Resolution::Full {
                *if slot == 0 { &mut self.post.heightmap_resolution } else { &mut self.post.splatmap_resolution } = resolution;
                self.post_op(key, IMPLEMENTED.resolution);
            }
        }
    }

    fn terrain(&mut self, s: &CustomMapSettings) {
        let Some(terrain) = &s.terrain else { return };
        let at = |key: &str| format!("/terrainConfiguration/{key}");
        self.reject(&at("islandConfig/enabled"), terrain.island.as_ref().is_some_and(|i| i.enabled));
        self.reject(&at("mountainConfig/reduceMountains"), terrain.reduce_mountains);
        self.reject(&at("flattenShoreAndBay"), terrain.flatten_shore_and_bay);
        self.reject(&at("biomeConfig/matchBiomePercentages"), terrain.match_biome_percentages);
        self.writes.axis(terrain.biome_axis_angle.as_deref(), terrain.loot_axis_angle.as_deref());
        // Narrowed as Newtonsoft does a JSON number into a `float` field: parse to double, then cast.
        if let Some(tiers) = &terrain.tiers {
            let w = &tiers.weights;
            (self.raw.tier0, self.raw.tier1, self.raw.tier2) = (w[0] as f32, w[1] as f32, w[2] as f32);
        }
        if let Some(biomes) = &terrain.biomes {
            let w = &biomes.weights;
            self.raw.biome_arid = w[0] as f32;
            self.raw.biome_temperate = w[1] as f32;
            self.raw.biome_tundra = w[2] as f32;
            self.raw.biome_arctic = w[3] as f32;
            if let Some(jungle) = terrain.jungle.filter(|j| *j != f64::from(self.raw.biome_jungle)) {
                self.writes.jungle(jungle);
            }
        }
    }

    /// The plain form is the game blacklist, lowercased because the game tests a lowercased name and
    /// RustMaps matches case-insensitively. That filters before placement and re-rolls the stage
    /// among what is left; it does not delete from a finished map.
    fn blocked_prefabs(&mut self, s: &CustomMapSettings) {
        for (i, entry) in s.blocked_prefabs.iter().enumerate() {
            if entry.percent.is_none() && entry.children.is_empty() {
                self.block(&entry.name.to_lowercase());
            } else {
                self.post.blocklist.push(entry.clone());
                let at = format!("/blockedPrefabs/{i}");
                if self.post_op(&at, IMPLEMENTED.blocklist) {
                    self.adapted(&at, &at, adapt::remove(entry));
                }
            }
        }
    }
}
