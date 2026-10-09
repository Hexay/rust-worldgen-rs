//! `GenerateRiverTopology` — order 25 at both sizes. Writes the topology map.
//!
//! Two halves. First every river paints `River` (16384) along its own width, newest river first
//! (`Rivers.AsEnumerable().Reverse()`), through [`adjust::sweep`] with `scaleWidthWithLength`;
//! then `MarkRiverside` — [`sidemark::dilate_and_mark`] — dilates the painted cells by six and tags
//! what it reaches with `Riverside` (32768) and, where the ground is steep, `Cliff` (2).
//!
//! `Circular` is computed from the raw walk in the game, before Smoothen/Resample, but no river is
//! ever circular, so the dump's `"circular": false` agrees.
//!
//! Size 1000 has no rivers, so this stage is a no-op there and only the 4500 run is evidence.

use crate::stagekit::path::{adjust, read_remeasured, sidemark};
use crate::stagekit::{StageCtx, StageOut};
use crate::unity::slerp;

pub(crate) const RIVER: i32 = 16384;
pub(crate) const RIVERSIDE: i32 = 32768;

pub(crate) fn run(ctx: &StageCtx) -> Result<StageOut, String> {
    let mut topology = ctx.input.topology.clone();
    let res = ctx.terrain.splat_res;
    let sampler = ctx.input.sampler(slerp::Model::default(), true);
    let native = crate::terrain::native::RustNative::load(ctx.dll)?;
    let noise = crate::stagekit::terrain_carve::simplex_unsigned(&native);

    let rivers = read_remeasured(ctx, "River")?;
    for river in rivers.iter().rev() {
        if river.topology == 0 {
            continue;
        }
        adjust::sweep(sampler.terrain, res, sampler.slerp, river, true, &noise, |x, z, fade, opacity| {
            // TODO: the C# compares against `0.3f`, which the road/rail stamp spells; this f64 `0.3`
            // is kept only because changing it is a behaviour change, not a refactor.
            if fade as f64 * opacity as f64 > 0.3 {
                topology[(z * res + x) as usize] |= river.topology;
            }
        });
    }

    sidemark::dilate_and_mark(&sampler, &mut topology, res, RIVER | RIVERSIDE, RIVERSIDE);
    Ok(StageOut { topology: Some(topology), ..Default::default() })
}
