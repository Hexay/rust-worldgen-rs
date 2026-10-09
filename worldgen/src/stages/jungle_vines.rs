//! `PlaceJungleVines : PlaceDecorUniform`. Its only override is `Process`, a `server.spawnVineTrees`
//! ConVar gate that is on in every capture, so the stage is the base walk with no location test.
//! The trace records the derived and the declaring frame of one call as two stage orders with
//! identical boundaries; `pipeline::schedule::parse` walks only the derived one.

use crate::stagekit::{StageCtx, StageOut};

pub(crate) fn run(ctx: &StageCtx) -> Result<StageOut, String> {
    crate::stages::decor::uniform::run_with(ctx, &|_| true)
}
