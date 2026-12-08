//! The `statics` rules the port replays: each sets a value the game derives once, which every later
//! reader takes. Anything else is refused at parse.

use super::{Overrides, StaticRule};
use crate::runtime::config::WorldConfig;

const INIT: &str = "TerrainMeta:Init";
const RIVERS: &str = "GenerateRiverLayout:Process";

/// `(after, type, member)`. `[]` fans out over a list's elements, as the probe's `Owners` does.
const MODELLED: [(&str, &str, &str); 4] = [
    (INIT, "TerrainMeta", "LootAxisAngle"),
    (INIT, "TerrainMeta", "BiomeAxisAngle"),
    // `World.Config` is built before `TerrainMeta.Init` and read by `GenerateBiome` after it.
    (INIT, "World", "Config.PercentageBiomeJungle"),
    (RIVERS, "TerrainMeta", "Path.Rivers[].Width"),
];

pub(super) fn check(rule: &StaticRule) -> Result<(), String> {
    let modelled = |(member, value): &(String, crate::formats::json::Value)| {
        value.number().is_some() && MODELLED.contains(&(rule.after.as_str(), rule.kind.as_str(), member.as_str()))
    };
    if rule.set.iter().all(modelled) {
        return Ok(());
    }
    let known: Vec<String> = MODELLED.iter().map(|(after, kind, member)| format!("{kind}.{member} after {after}")).collect();
    Err(format!("only numbers for {} are modelled", known.join(", ")))
}

impl Overrides {
    /// The last write of `member`, narrowed as Newtonsoft narrows a double into a `float` member.
    fn static_f32(&self, after: &str, kind: &str, member: &str) -> Option<f32> {
        self.statics
            .iter()
            .filter(|rule| rule.after == after && rule.kind == kind)
            .flat_map(|rule| &rule.set)
            .filter(|(m, _)| m == member)
            .filter_map(|(_, value)| value.number())
            .next_back()
            .map(|n| n as f32)
    }

    /// `TerrainMeta.LootAxisAngle` / `BiomeAxisAngle` after `TerrainMeta.Init` derived them.
    pub fn axis_angles(&self, loot: f32, biome: f32) -> (f32, f32) {
        (
            self.static_f32(INIT, "TerrainMeta", "LootAxisAngle").unwrap_or(loot),
            self.static_f32(INIT, "TerrainMeta", "BiomeAxisAngle").unwrap_or(biome),
        )
    }

    /// `World.Config` as the stages read it, `config` being what the load left there.
    pub fn world_config(&self, config: &WorldConfig) -> WorldConfig {
        let jungle = self.static_f32(INIT, "World", "Config.PercentageBiomeJungle");
        WorldConfig { biome_jungle: jungle.unwrap_or(config.biome_jungle), ..config.clone() }
    }

    /// Every river's `PathList.Width` after `GenerateRiverLayout` built them at the literal 8.
    pub fn river_width(&self) -> Option<f32> {
        self.static_f32(RIVERS, "TerrainMeta", "Path.Rivers[].Width")
    }
}
