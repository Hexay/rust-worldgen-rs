//! `GenerateErosion` as a registry stage, so the whole-pipeline captures score it alongside
//! everything else.
//!
//! The simulation itself is [`crate::stages::erosion`]; the per-iteration oracle is `verify.ps1`.
//!
//! Claimed output is `height`. Erosion also produces the delta and angle maps that
//! [`crate::stages::erosion_splat`] reads 120 orders later, but neither is a snapshot layer — see
//! [`crate::stagekit::Handoff::erosion_delta`].
//!
//! This is a minute of work at 4500. The stage runner is a one-stage-per-invocation tool, so that
//! cost lands only when the sweep reaches this order.

use crate::math::mathx;
use crate::stages::erosion;
use crate::stagekit::{StageCtx, StageOut};

pub(crate) fn run(ctx: &StageCtx) -> Result<StageOut, String> {
    // Absence-keyed, like every other trace-free fallback: a work directory has no `snapshots/`, so
    // nothing downstream can take the snapshot route and this run has to carry the products itself.
    // Where a capture exists this stays HEIGHT_ONLY, which is what keeps the fused path and avoids
    // materialising the 85 MB angle map at 4500 on every sweep.
    let standalone = !ctx.trace.join("snapshots").is_dir();
    let eroded = erosion::run(&erosion::Input {
        height: &ctx.input.height,
        topology: &ctx.input.topology,
        terrain: ctx.terrain,
        // `TerrainMeta.OceanLevel` is zero for every world the captures cover; the field exists
        // because the C# reads it, not because a capture has ever set it.
        ocean_level: 0.0,
        trig: mathx::Trig::Burst,
        // `ctx.par`, not `Par::new(0)`: a fleet run asking for serial erosion must get it.
        par: ctx.par,
        trace: erosion::Trace::default(),
        quirks: erosion::Quirks::default(),
        profile: false,
        domains: false,
        activity: false,
        // On in the walk: it moves only water/flux/velocity, which never leave the stage. Height
        // must stay bit-identical — `cost` prints the hash. See docs/perf/PERF-EROSION.md §18.
        freeze: Some(erosion::DEFAULT_FREEZE),
        keep: if standalone { erosion::Keep { delta: true, angle: false } } else { erosion::Keep::HEIGHT_ONLY },
        backend: erosion::Backend::from_env(),
    });

    // `eroded.delta` is `None` unless `standalone` asked for it — see `Handoff::erosion_delta`.
    Ok(StageOut { height: Some(eroded.height), erosion_delta: eroded.delta, ..StageOut::default() })
}
