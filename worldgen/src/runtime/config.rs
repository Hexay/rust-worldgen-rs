//! The generation-relevant slice of Facepunch's `WorldConfig`. Only the tier and biome
//! percentages reach the native generators; the rest of the config gates later stages.

#[derive(Clone, Copy, Debug)]
pub struct WorldConfig {
    pub(crate) tier0: f32,
    pub(crate) tier1: f32,
    pub(crate) tier2: f32,
    pub(crate) biome_arid: f32,
    pub(crate) biome_temperate: f32,
    pub(crate) biome_tundra: f32,
    pub(crate) biome_arctic: f32,
    pub(crate) biome_jungle: f32,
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
        }
    }
}
