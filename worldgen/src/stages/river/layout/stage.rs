//! `GenerateRiverLayout` as a registry stage.
//!
//! The walk itself is [`crate::stages::river::layout`]; `verify.ps1` scores the walk step by step,
//! this registration scores the finished `PathList` set against the boundary. Only the latter
//! catches a pruning constant change — see [`crate::stages::river::layout::RIVER_SPACING_SQR`].
//!
//! Size 1000 generates no rivers at all, so only 4500 is evidence here.
//!
//! Claimed output is the `"River"` path list. The stage writes no map: the carve into height and
//! splat is `GenerateRiverTerrain` and `GenerateRiverTexture`, 2 and 3 orders later.

use crate::terrain::native::RustNative;
use crate::unity::slerp;
use crate::stagekit::{StageCtx, StageOut};
use crate::stages::river::layout;

pub(crate) fn run(ctx: &StageCtx) -> Result<StageOut, String> {
    let native = RustNative::load(ctx.dll)?;
    // `Noise.SimplexUnsigned(x)` — the game's own 1D simplex, remapped to [0.5, 1.5]. The river
    // width sampler bottoms out in it, and it is x86-64 rather than IL, so it is called rather
    // than reimplemented. See `PathList.GetRadius`.
    let noise = crate::stagekit::terrain_carve::simplex_unsigned(&native);
    let sampler = ctx.input.sampler(slerp::Model::default(), true);

    let generated = layout::generate(&sampler, &noise);
    Ok(StageOut { paths: vec![("River", generated.rivers)], ..StageOut::default() })
}
