//! `TerrainBiome.Enum` and `TerrainTopology.Enum`, and the parser for how the probe writes them.
//!
//! `StagePatches` dumps enum fields via `ToString()`, so a stage's masks arrive as either a signed
//! integer ("-1", "0") or a comma-separated name list ("Beachside, Beach, Ocean"). Both spellings
//! have to round-trip, and an unrecognised name must be an error — a silently dropped flag turns a
//! reject into an accept.

pub(crate) const BIOMES: [(&str, i32); 6] = [
    ("Arid", 1),
    ("Temperate", 2),
    ("Tundra", 4),
    ("Arctic", 8),
    ("Jungle", 16),
    ("DeepSea", 32),
];

/// `TerrainSplat.Enum`. The index of each bit is its channel, which is what
/// [`crate::terrain::splatmap::type_to_index`] returns.
///
/// Cross-checked against `TerrainSplatMap.RemoveSplat`'s own biome switch, which maps Arid to
/// `TypeToIndex(4)`, Temperate and Tundra to `TypeToIndex(16)` and Arctic to `TypeToIndex(2)` — so
/// 4 is Sand, 16 is Grass and 2 is Snow, independently of this table.
pub(crate) const SPLATS: [(&str, i32); 8] = [
    ("Dirt", 1 << 0),
    ("Snow", 1 << 1),
    ("Sand", 1 << 2),
    ("Rock", 1 << 3),
    ("Grass", 1 << 4),
    ("Forest", 1 << 5),
    ("Stones", 1 << 6),
    ("Gravel", 1 << 7),
];

pub const TOPOLOGIES: [(&str, i32); 31] = [
    ("Field", 1 << 0),
    ("Cliff", 1 << 1),
    ("Summit", 1 << 2),
    ("Beachside", 1 << 3),
    ("Beach", 1 << 4),
    ("Forest", 1 << 5),
    ("Forestside", 1 << 6),
    ("Ocean", 1 << 7),
    ("Oceanside", 1 << 8),
    ("Decor", 1 << 9),
    ("Monument", 1 << 10),
    ("Road", 1 << 11),
    ("Roadside", 1 << 12),
    ("Swamp", 1 << 13),
    ("River", 1 << 14),
    ("Riverside", 1 << 15),
    ("Lake", 1 << 16),
    ("Lakeside", 1 << 17),
    ("Offshore", 1 << 18),
    ("Rail", 1 << 19),
    ("Railside", 1 << 20),
    ("Building", 1 << 21),
    ("Cliffside", 1 << 22),
    ("Mountain", 1 << 23),
    ("Clutter", 1 << 24),
    ("Alt", 1 << 25),
    ("Tier0", 1 << 26),
    ("Tier1", 1 << 27),
    ("Tier2", 1 << 28),
    ("Mainland", 1 << 29),
    ("Hilltop", 1 << 30),
];

pub(crate) fn parse(text: &str, table: &[(&str, i32)]) -> Result<i32, String> {
    let text = text.trim();
    if let Ok(value) = text.parse::<i32>() {
        return Ok(value);
    }
    text.split(',').try_fold(0, |mask, name| {
        let name = name.trim();
        table
            .iter()
            .find(|(known, _)| *known == name)
            .map(|(_, bit)| mask | bit)
            .ok_or(format!("unknown flag {name:?}"))
    })
}
