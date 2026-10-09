//! `GenerateTerrainMesh` — the sole producer of the `.map` file's seventh layer, `terrain`.
//!
//! ```csharp
//! public override bool RunOnCache => true;
//! public override void Process(uint seed)
//! {
//!     if (!World.Cached)
//!     {
//!         World.AddMap("terrain", TerrainMeta.HeightMap.ToByteArray());
//!     }
//!     TerrainMeta.HeightMap.ApplyToTerrain();
//! }
//! ```
//!
//! Despite the name it builds no mesh. `ToByteArray` is a pure read; `ApplyToTerrain` pushes the
//! height map into the Unity `Terrain` component for display and collision and writes nothing back
//! into `TerrainMeta`. So the stage mutates no worldgen state — its `-in` and `-out` snapshots are
//! byte-identical on every map at both sizes — and yet it is **in scope**, because
//! `WorldSerialization` is exactly `{size, maps[], prefabs[], paths[]}` and this `AddMap` is one of
//! the seven `maps[]` entries.
//!
//! ## The one thing this stage decides
//!
//! *When* the height map is snapshotted. `terrain` is taken here, at order 161/162 — **before**
//! `ProcessProceduralObjects` at order 172/173 bakes the road and rail mesh colliders into the
//! height map — whereas `GenerateTextures` takes the `height` layer at order 351/7220, after. The
//! two layers are the same length and differ in content, and getting the order wrong swaps them
//! silently. Measured on both `-all2` captures:
//!
//! ```text
//! layers/terrain.bin == snapshots/161-GenerateTerrainMesh/height.bin   (1000, byte-identical)
//! layers/terrain.bin == snapshots/162-GenerateTerrainMesh/height.bin   (4500, byte-identical)
//! layers/terrain.bin != snapshots/172-ProcessProceduralObjects/height.bin
//! ```
//!
//! ## What is verifiable
//!
//! The `StageOut` below is an identity claim and is **vacuous by construction** — it exists only so
//! the runner has something to score, exactly as [`super::textures`] does. The real evidence is
//! [`world_map`] against the captured `layers/terrain.bin`, in `tests`.

use crate::stagekit::{StageCtx, StageOut};
#[cfg(test)]
use crate::terrain::{context::Context, maps};

pub(crate) fn run(ctx: &StageCtx) -> Result<StageOut, String> {
    Ok(StageOut { height: Some(ctx.input.height.clone()), ..StageOut::default() })
}

/// The single `World.AddMap` payload. `ToByteArray` reinterprets the native array, so the bytes are
/// the `i16` elements in index order, little-endian — the same encoding the trace uses for both
/// `layers/*.bin` and the map snapshots, so the three are directly comparable.
#[cfg(test)]
pub(crate) fn world_map(input: &Context) -> (&'static str, Vec<u8>) {
    ("terrain", maps::to_bytes_i16(&input.height))
}

#[cfg(test)]
mod tests;
