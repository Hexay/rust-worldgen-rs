//! `GenerateRailTopology` — the same stage as `GenerateRoadTopology` with `Rail`/`Railside` in
//! place of `Road`/`Roadside`, over `TerrainMeta.Path.Rails`. The two `Process` bodies differ only
//! in the list and the literals `1572864`/`1048576`; see [`adjust::topology_stage`].
//!
//! **Size 1000 has no rails**, so the size-1000 run scores a copy of its input.

use crate::stagekit::path::adjust;
use crate::stagekit::{StageCtx, StageOut};

pub(crate) const RAIL: i32 = 1 << 19;
pub(crate) const RAILSIDE: i32 = 1 << 20;

pub(crate) fn run(ctx: &StageCtx) -> Result<StageOut, String> {
    adjust::topology_stage(ctx, "Rail", RAIL | RAILSIDE, RAILSIDE)
}

#[cfg(test)]
mod tests;
