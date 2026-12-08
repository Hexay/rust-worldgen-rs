//! What the stages are built from: the stage contract ([`StageCtx`] in, [`StageOut`] back) and
//! the machinery several stages share — paths, A*, the placer, the monument model, the dungeon
//! libraries, the path carve.
//!
//! Nothing here imports `crate::stages`; a module used by one stage family only lives in that
//! family's directory instead (`stages/rail/common.rs`).

use crate::terrain::context::Context;

mod ctx;
mod handoff;
mod out;

pub use ctx::StageCtx;
pub use handoff::{Handoff, RiversSeen};
pub use out::{SpawnClaim, StageOut};

pub(crate) mod dungeon;
pub mod monument;
pub mod path;
pub(crate) mod pathfinder;
pub mod placer;
pub(crate) mod terrain_carve;
pub(crate) mod water_colliders;

/// Prefix on a stage's `Err` that means **this trace cannot test me**, as opposed to "I got it
/// wrong". `lab/stage.rs` exits 0 on it and `verify.ps1` maps it to SKIP — the same distinction the
/// runner already draws for an unported class and a missing snapshot.
///
/// It is for a *missing input*, never for a gate the port has not transcribed: a stage that cannot
/// evaluate a rule it is supposed to evaluate must still fail. The only user today is the
/// `EnvironmentVolumeCheck` on `decor/cliff_jutting*` and `decor/cliff_coastal`, whose scene volume
/// set is per-world state that no size-4500 capture carries — see CAPTURE-GAPS.
pub const UNTESTABLE: &str = "UNTESTABLE";

/// Fold a stage's output into the world state, for a driver that runs stages back to back instead
/// of reloading each one's captured boundary.
///
/// Only claimed layers are written: a stage that returns `None` for a map did not touch it, and the
/// previous value has to carry forward. That is why this takes the context mutably rather than
/// building a fresh one — the unclaimed layers are the ones with no other source.
pub(crate) fn apply(out: StageOut, into: &mut Context) {
    if let Some(height) = out.height {
        into.height = height;
    }
    if let Some(topology) = out.topology {
        into.topology = topology;
    }
    if let Some(biome) = out.biome {
        into.biome = biome.into();
    }
    if let Some(splat) = out.splat {
        into.splat = splat;
    }
    if let Some(water) = out.water {
        into.water = Some(water);
    }
    if let Some(alpha) = out.alpha {
        into.alpha = Some(alpha);
    }
    if let Some(placement) = out.placement {
        into.placement = Some(placement);
    }
}

/// A fresh copy of the maps a `TerrainModifier` can write. A stage that runs them mutates the maps
/// in place as it walks, and the runner's `input` is shared, so it cannot be written through.
///
/// The biome map is lent, not copied — nothing writes it through a `Context`. Water and alpha are
/// left out: no stage reads either off its boundary copy (they go to `ctx.input`), and neither is
/// in [`claim`], so the walk's own carry forward untouched whatever this holds.
pub(crate) fn boundary(ctx: &StageCtx) -> Context {
    Context {
        terrain: crate::terrain::Terrain::new(ctx.terrain.size, ctx.terrain.position.y),
        height: ctx.input.height.clone(),
        topology: ctx.input.topology.clone(),
        biome: std::sync::Arc::clone(&ctx.input.biome),
        splat: ctx.input.splat.clone(),
        placement: ctx.input.placement.clone(),
        water: None,
        alpha: None,
    }
}

/// The four maps a `TerrainModifier` can reach. All four are claimed whatever the folder actually
/// writes: claiming a map the stage left alone asserts the port did not write one either, which is
/// a stronger statement than staying silent about it.
pub(crate) fn claim(context: Context) -> StageOut {
    StageOut {
        height: Some(context.height),
        topology: Some(context.topology),
        splat: Some(context.splat),
        placement: context.placement,
        ..StageOut::default()
    }
}

/// The claim of a stage that returned before doing anything — a `WorldConfig` switch, or a folder
/// the prefab filter emptied. An empty claim would read as a failure; see [`StageOut::is_empty`].
pub(crate) fn unchanged(ctx: &StageCtx) -> StageOut {
    claim(boundary(ctx))
}
