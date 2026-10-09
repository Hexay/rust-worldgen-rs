//! `GenerateRoadTopology` — stamps `Road` along every road path, dilates that into `Roadside`, and
//! resets the placement map. The body is shared with `GenerateRailTopology`; see
//! [`adjust::topology_stage`].

use crate::stagekit::path::adjust;
use crate::stagekit::{StageCtx, StageOut};

pub(crate) const ROAD: i32 = 1 << 11;
pub(crate) const ROADSIDE: i32 = 1 << 12;

pub(crate) fn run(ctx: &StageCtx) -> Result<StageOut, String> {
    adjust::topology_stage(ctx, "Road", ROAD | ROADSIDE, ROADSIDE)
}
