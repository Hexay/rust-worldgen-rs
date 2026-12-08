//! `GenerateTextures` — the stage that copies the finished terrain maps into the `World` map
//! dictionary, i.e. the stage that produces the `.map` file's payload:
//!
//! ```csharp
//! public override bool RunOnCache => true;
//! public override void Process(uint seed)
//! {
//!     if (!World.Cached)
//!     {
//!         World.AddMap("height",   TerrainMeta.HeightMap.ToByteArray());
//!         World.AddMap("splat",    TerrainMeta.SplatMap.ToByteArray());
//!         World.AddMap("biome",    TerrainMeta.BiomeMap.ToByteArray());
//!         World.AddMap("topology", TerrainMeta.TopologyMap.ToByteArray());
//!         World.AddMap("alpha",    TerrainMeta.AlphaMap.ToByteArray());
//!         World.AddMap("water",    TerrainMeta.WaterMap.ToByteArray());
//!     }
//!     else
//!     {
//!         TerrainMeta.HeightMap.FromByteArray(World.GetMap("height"));
//!     }
//! }
//! ```
//!
//! `TerrainMap<T>.ToByteArray` is `src.Reinterpret<byte>(sizeof(T)).ToArray()` — a pure read of the
//! map's source array. **No terrain state changes.** The `Cached` arm never runs during generation
//! (`World.Cached` is false when a map is being generated rather than loaded), so during a procedural
//! run this stage is a no-op on every map, at every size, and its `-in` and `-out` snapshots are
//! byte-identical in both captures. The seed is unused; `Mode`/`Description` are the only fields and
//! neither is read.
//!
//! ## What is actually verifiable here
//!
//! Scoring the six layers against the `-out` snapshot is therefore *vacuous by construction* at both
//! sizes — identity would pass. The stage's real product is not a map, it is the six named blobs in
//! `World`, and the trace does record those: `layers/{height,splat,biome,topology,alpha,water}.bin`
//! plus `layers.json`. [`world_maps`] builds exactly those six, in `AddMap` order, and
//! `tests::the_world_layers_match_the_boundary_maps` scores them byte-for-byte against the captured
//! `layers/` directory in both traces. That is the evidence for this stage; the `stage --order` run
//! only confirms it writes nothing.
//!
//! (`layers/terrain.bin` is not this stage's — it is a seventh `AddMap` from elsewhere in the
//! pipeline, and it differs from `height.bin`.)

use crate::stagekit::{StageCtx, StageOut};
#[cfg(test)]
use crate::terrain::{context::Context, maps};

pub(crate) fn run(ctx: &StageCtx) -> Result<StageOut, String> {
    Ok(StageOut {
        height: Some(ctx.input.height.clone()),
        splat: Some(ctx.input.splat.clone()),
        biome: Some(ctx.input.biome.to_vec()),
        topology: Some(ctx.input.topology.clone()),
        alpha: ctx.input.alpha.clone(),
        water: ctx.input.water.clone(),
        placement: None,
        procedural: Vec::new(),
        paths: Vec::new(),
        procgen: Vec::new(),
        prefabs: None,
        added: Vec::new(),
        erosion_delta: None,
    })
}

/// The six `World.AddMap` payloads, named and ordered exactly as `Process` adds them.
///
/// `ToByteArray` reinterprets the native array, so the bytes are the element bytes in index order,
/// little-endian on x86-64 — which is also how the trace's `layers/*.bin` and the map snapshots are
/// written, so the three are directly comparable.
#[cfg(test)]
pub(crate) fn world_maps(input: &Context) -> Result<Vec<(&'static str, Vec<u8>)>, String> {
    let water = input.water.as_ref().ok_or("no water map at this boundary")?;
    let alpha = input.alpha.as_ref().ok_or("no alpha map at this boundary")?;
    Ok(vec![
        ("height", maps::to_bytes_i16(&input.height)),
        ("splat", input.splat.clone()),
        ("biome", input.biome.to_vec()),
        ("topology", input.topology.iter().flat_map(|v| v.to_le_bytes()).collect()),
        ("alpha", alpha.clone()),
        ("water", maps::to_bytes_i16(water)),
    ])
}

#[cfg(test)]
mod tests;
