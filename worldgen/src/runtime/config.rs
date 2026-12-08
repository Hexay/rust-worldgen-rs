//! Facepunch's `WorldConfig` (`WorldConfig.cs`): the tier and biome weights the native generators
//! take, the eight switches stages check before doing their work, and the prefab blacklist and
//! whitelist `Prefab.Load(folder)` filters with. JSON in and out is `formats::worldconfig`.

#[cfg(test)]
mod tests;

#[derive(Clone, Debug, PartialEq)]
pub struct WorldConfig {
    pub tier0: f32,
    pub tier1: f32,
    pub tier2: f32,
    pub biome_arid: f32,
    pub biome_temperate: f32,
    pub biome_tundra: f32,
    pub biome_arctic: f32,
    pub biome_jungle: f32,
    pub main_roads: bool,
    pub side_roads: bool,
    pub trails: bool,
    pub rivers: bool,
    pub powerlines: bool,
    pub above_ground_rails: bool,
    pub below_ground_rails: bool,
    pub underwater_labs: bool,
    pub prefab_blacklist: Vec<String>,
    pub prefab_whitelist: Vec<String>,
}

impl Default for WorldConfig {
    fn default() -> Self {
        WorldConfig {
            tier0: 0.3,
            tier1: 0.3,
            tier2: 0.4,
            biome_arid: 0.4,
            biome_temperate: 0.15,
            biome_tundra: 0.15,
            biome_arctic: 0.3,
            biome_jungle: 0.5,
            main_roads: true,
            side_roads: true,
            trails: true,
            rivers: true,
            powerlines: true,
            above_ground_rails: true,
            below_ground_rails: true,
            underwater_labs: true,
            prefab_blacklist: Vec::new(),
            prefab_whitelist: Vec::new(),
        }
    }
}

impl WorldConfig {
    /// `LoadFromWorldConfig(data)` applied to a fresh `WorldConfig`: what `World.Config` holds after
    /// the game loads `world.configfile`. Every loaded config goes through this, `{}` included; a
    /// server started without one never does. Jungle is never copied: the target keeps its class
    /// default (readback 0.5 for a file setting 1.0, `26139947-1000-12345-cfg-jungle`).
    pub fn loaded(&self) -> WorldConfig {
        let [tier0, tier1, tier2] = renormalise([self.tier0, self.tier1, self.tier2], 1);
        let [biome_arid, biome_temperate, biome_tundra, biome_arctic] = renormalise(
            [self.biome_arid, self.biome_temperate, self.biome_tundra, self.biome_arctic],
            1,
        );
        let biome_jungle = WorldConfig::default().biome_jungle;
        WorldConfig { tier0, tier1, tier2, biome_arid, biome_temperate, biome_tundra, biome_arctic, biome_jungle, ..self.clone() }
    }

    /// `IsPrefabAllowed`: an ordinal substring test against the whole lowercased name, blacklist
    /// first, then — only when non-empty — the whitelist.
    pub fn is_prefab_allowed(&self, name: &str) -> bool {
        if self.prefab_blacklist.iter().any(|item| name.contains(item.as_str())) {
            return false;
        }
        self.prefab_whitelist.is_empty() || self.prefab_whitelist.iter().any(|item| name.contains(item.as_str()))
    }

    /// `FindPrefabNames(folder, useWorldConfig: true)`'s test for one member of `folder`.
    pub fn allows(&self, folder: &str, asset: &str) -> bool {
        !self.filters_prefabs() || self.is_prefab_allowed(&game_name(folder, asset))
    }

    pub fn filters_prefabs(&self) -> bool {
        !self.prefab_blacklist.is_empty() || !self.prefab_whitelist.is_empty()
    }
}

/// The string `FindPrefabNames` tests: the folder as the stage passed it to `Prefab.Load`, trailing
/// slashes trimmed and lowercased, then `/` + the GameObject's name + `.prefab`. Built from the
/// folder rather than the asset's own path, which differs for a prefab in a subfolder.
pub fn game_name(folder: &str, asset: &str) -> String {
    let folder = folder.trim_end_matches('/').to_lowercase();
    let folder = if folder.starts_with("assets/") { folder } else { format!("assets/bundled/prefabs/autospawn/{folder}") };
    let file = asset.rsplit('/').next().unwrap_or(asset).to_lowercase();
    let stem = file.strip_suffix(".prefab").unwrap_or(&file);
    format!("{folder}/{stem}.prefab")
}

/// `float num = a + b + …;` then `field = x / num;`. Mono adds the `float` operands in double and
/// narrows once, at the local; each quotient narrows at its field store. A non-positive (or NaN) sum
/// selects `fallback` alone.
fn renormalise<const N: usize>(weights: [f32; N], fallback: usize) -> [f32; N] {
    let sum = weights[1..].iter().fold(weights[0] as f64, |sum, &w| sum + w as f64) as f32;
    if sum > 0.0 {
        weights.map(|w| (w as f64 / sum as f64) as f32)
    } else {
        std::array::from_fn(|i| if i == fallback { 1.0 } else { 0.0 })
    }
}
