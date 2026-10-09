//! `GenerateRoadTexture` — `PathList.AdjustTerrainTexture` over every road, in reverse list order.
//! The body is shared with `GenerateRailTexture`; see [`adjust::paint_texture`].
//!
//! ## Its input is a path dump, not a map
//!
//! The roads exist only as `PathList` objects; nothing about them is in the layers. The `-in`
//! snapshot's `paths.json`/`paths.bin` hold the nodes, the tangents and every carving parameter, so
//! the stage is reproducible without porting the layout stages that built them.
//!
//! `PathInterpolator.MinIndex`/`MaxIndex` are *not* dumped. They are assumed to be the defaults,
//! `0` and `count - 1`, which is what `Resample` leaves them at; no road stage between the layout
//! and here trims. If a future capture disagrees the symptom is a whole path painted too long.
//!
//! ## What paints
//!
//! Per metre of path the stage rasterises the quad spanning the previous cross-section to this one,
//! and for every splat cell inside it calls `TerrainSplatMap.SetSplat(x, z, Splat, v)` with `v` the
//! radial falloff times the end-taper opacity. `SetSplat` is *not* a blend towards `v`: it writes
//! `v` into the channel outright and rescales the other seven by `(1 - v) / (1 - old)` so the cell
//! still sums to one. See [`crate::terrain::splatmap`] for the three consequences that has, and for
//! why this call site is `Eval::Mono` where `GenerateErosionSplat` is `Burst`.

use crate::stagekit::path::adjust;
use crate::stagekit::{StageCtx, StageOut};

pub(crate) fn run(ctx: &StageCtx) -> Result<StageOut, String> {
    adjust::paint_texture(ctx, "Road")
}
