//! `WaterLevel` and `TerrainWaterMap`, as world generation reaches them — no waves, no water
//! volumes, no PhysX.
//!
//! Every caller during generation passes `waves: false, volumes: false`, and the server has neither
//! a `WaterSystem.Instance` nor a `WaterSystem.Collision` at that point, so three of `GetWaterInfo`'s
//! four branches are unreachable and the whole family collapses to two small functions. They are
//! here rather than on [`crate::terrain::sample::Sampler`] because the water map is not one of the four maps
//! a sampler borrows — it is `Option` on the context, absent from any boundary captured without
//! `MAPX_SNAPSHOT_FULL`, and a caller has to decide what an absence means. Passing the slice makes
//! that decision visible at the call site.
//!
//! First user is [`crate::stagekit::monument::boatpath`]. `DecorSwim` is the obvious second:
//! `prefab/decor_component.rs` still collapses it to `pos.y = 0`, though the monument boundaries
//! do carry the water map.

use crate::terrain::sample::{Sampler, SHORT_2_FLOAT};
use crate::unity::Vec3;

/// `WaterSystem.OceanLevel`. The backing field is `private static float oceanLevel = 0f` and the
/// setter only ever runs from the ocean simulation, which the server does not create during world
/// generation. Named rather than inlined because a non-zero ocean level would move every water
/// query at once, and a bare `0.0` would not say where to look.
pub(crate) const OCEAN_LEVEL: f32 = 0.0;

/// `TerrainTopology.Enum.Ocean | TerrainTopology.Enum.Oceanside` — the literal `384` in
/// `WaterLevel.GetWaterLevel`.
pub(crate) const OCEAN_TOPOLOGY: i32 = 0x80 | 0x100;

/// `WaterLevel.GetOverallWaterDepth(pos, waves: false, volumes: false)`.
///
/// With both flags off, `GetWaterInfo`'s volume and `WaterSystem.Collision` branches are
/// unreachable, so the whole call collapses to `Mathf.Max(0f, waterLevel - terrainHeight)`.
/// `isValid` never enters the result: it gates `currentDepth`'s inputs, not `overallDepth`'s.
pub(crate) fn overall_depth(sampler: &Sampler, water: &[i16], pos: Vec3) -> f32 {
    (level(sampler, water, pos) - sampler.get_height(pos)).max(0.0)
}

/// `WaterLevel.GetWaterLevel(pos, waves: false)`.
///
/// <!-- spec: Assembly-CSharp/WaterLevel -->
/// ```csharp
/// waves = waves && WaterSystem.Instance != null;
/// float normX = TerrainMeta.NormalizeX(pos.x);
/// float normZ = TerrainMeta.NormalizeZ(pos.z);
/// float num = (TerrainMeta.WaterMap ? TerrainMeta.WaterMap.GetHeight(pos) : TerrainMeta.Position.y);
/// float num2 = WaterSystem.OceanLevel;
/// OceanSimulation oceanSimulation = (waves ? WaterSystem.Instance.GetOceanSimulation(pos) : null);
/// if (waves)
/// {
///     num2 += oceanSimulation.MaxLevel();
/// }
/// if (num < num2 && (!TerrainMeta.TopologyMap || TerrainMeta.TopologyMap.GetTopology(normX, normZ, 384)))
/// {
///     float num3 = WaterSystem.OceanLevel;
///     if (waves)
///     {
///         num3 += oceanSimulation.GetHeight(pos);
///     }
///     return Mathf.Max(num, num3);
/// }
/// return num;
/// ```
///
/// `waves` is false at every generation call site and `WaterSystem.Instance` is null besides, so both
/// `oceanSimulation` branches are dead here — quoted rather than elided so `decomp:rot` can check the
/// whole body, since an elision is indistinguishable from the game having changed.
///
/// The `Mathf.Max` always yields the ocean level, the branch having already required
/// `num < num2` — kept in the `max` form because that is the transcription and it stays correct if
/// the ocean level ever moves. **Do not drop the clause**: without it a below-zero water map reads
/// as no water at all, so the whole ocean becomes dry land, which downstream looks exactly like a
/// working gate that happens to reject everything.
pub(crate) fn level(sampler: &Sampler, water: &[i16], pos: Vec3) -> f32 {
    let height = map_height(sampler, water, pos);
    let norm_x = sampler.normalize_x(pos.x);
    let norm_z = sampler.normalize_z(pos.z);
    let ocean = sampler.get_topology_norm(norm_x, norm_z) & OCEAN_TOPOLOGY != 0;
    if height < OCEAN_LEVEL && ocean {
        height.max(OCEAN_LEVEL)
    } else {
        height
    }
}

/// `TerrainWaterMap.GetHeight(Vector3)`.
///
/// **Not the height map's sampler, and the difference is rounding rather than addressing.**
/// `TerrainHeightMap` goes through `HeightMapData.GetHeight01`, which suppresses the neighbour
/// *step* at the far edge; this one clamps the neighbour *index* with `Mathf.Min(x + 1, res - 1)`.
/// Those two select the same four cells with the same weights at every input — the weight on a
/// suppressed step is zero either way.
///
/// What differs is where the value narrows. The height map's is a single wide expression with one
/// `float` local in it, so only the lower row rounds; this one is three separate `Mathf.Lerp` calls,
/// so **both** rows round before they are blended. That is worth a few ulps on a curved field and
/// nothing on a flat or linear one, which is what makes it dangerous: no spot check separates them.
/// `boatpath::tests::the_water_sampler_is_not_the_height_sampler` searches a hashed field for a case
/// that does, so the two stay separate transcriptions.
///
/// The water map shares the height map's resolution (`TerrainWaterMap.Setup` takes
/// `terrainData.heightmapResolution`), so `water` is indexed exactly like `sampler.height`.
pub(crate) fn map_height(sampler: &Sampler, water: &[i16], pos: Vec3) -> f32 {
    let terrain = sampler.terrain;
    let res = terrain.height_res;
    let last = res - 1;
    let fx = sampler.normalize_x(pos.x) * last as f32;
    let fz = sampler.normalize_z(pos.z) * last as f32;
    let x0 = crate::unity::clamp_int(fx as i32, 0, last);
    let z0 = crate::unity::clamp_int(fz as i32, 0, last);
    let x1 = (x0 + 1).min(last);
    let z1 = (z0 + 1).min(last);

    let at = |x: i32, z: i32| f32::from(water[(z * res + x) as usize]) * SHORT_2_FLOAT;
    let tx = fx - x0 as f32;
    let lower = crate::unity::lerp(at(x0, z0), at(x1, z0), tx);
    let upper = crate::unity::lerp(at(x0, z1), at(x1, z1), tx);
    let height01 = crate::unity::lerp(lower, upper, fz - z0 as f32);
    crate::terrain::sample::denormalize_y(terrain, height01)
}
