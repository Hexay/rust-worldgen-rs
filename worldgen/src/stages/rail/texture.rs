//! `GenerateRailTexture` — the same `PathList.AdjustTerrainTexture` sweep as
//! [`crate::stages::road::texture`], over `TerrainMeta.Path.Rails` instead of `Roads`.
//! A no-op at size 1000, which has no rails.

use crate::stagekit::path::adjust;
use crate::stagekit::{StageCtx, StageOut};

pub(crate) fn run(ctx: &StageCtx) -> Result<StageOut, String> {
    adjust::paint_texture(ctx, "Rail")
}
