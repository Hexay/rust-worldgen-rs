//! `PlaceCliffs.Process` — the fourth placer, and the only one that is not a grid walk.
//!
//! Two instances, both `decor/cliff_coastal`: order 109 (Coastal Cliffs) and order 111 (Coastal
//! Cliffs Small).
//!
//! Instead of a grid it throws `RoundToInt(size.x * size.z * 0.001 * RetryMultiplier)` random darts
//! — 100 000 at size 1000 — and on each one walks a *scale* ladder from `MaxCliffScale` down to
//! `MinCliffScale`, taking the first scale that survives every gate. A survivor then chains: the
//! placed cliff's male socket is matched to another cliff's female socket, recursively, building a
//! run of cliffs along the coast.
//!
//! Three things that are easy to miss:
//!
//! - **The retry counter is mutated by the body.** Each chained cliff does `i++`, so a long chain
//!   consumes retries. The loop is spelled as a `while` here for exactly that reason.
//! - **The three candidate arrays are different.** `array2` (both sockets) is what the dart draws
//!   from; `array3` (male) and `array4` (female) are what the chain draws from. In
//!   `decor/cliff_coastal` all eight prefabs have both, so all three arrays are equal — but the
//!   partition is still applied, because a folder where they differ would silently pick wrong.
//! - **The pivot filter is compared against the roll, but the chain's is compared against 0.5.**
//!
//! Every `cliff_coastal` prefab carries an `EnvironmentVolumeCheck`, whose `Check` is
//! `!EnvironmentManager.Check(obb, Type)` — a query against the scene's registered volumes rather
//! than against any map; [`crate::prefab::envvolume`] evaluates it.

pub(crate) mod cliff_chain;
mod process;
mod stage;

pub(crate) use process::place;
pub(crate) use stage::run;

use crate::stagekit::placer::{Counters, Placed};
use crate::prefab::spawnfilter::SpawnFilter;
use crate::prefab::terrainanchor::AnchorMode;


/// The stage's own scene fields. The `*Initial` half applies to a dart, the `*Repeat` half to a
/// chained cliff.
pub(crate) struct Instance {
    pub(crate) filter: SpawnFilter,
    pub(crate) retry_multiplier: i32,
    pub(crate) cutoff_slope_initial: i32,
    pub(crate) min_terrain_height: i32,
    pub(crate) max_terrain_height: i32,
    pub(crate) min_cliff_height: i32,
    pub(crate) max_cliff_height: i32,
    pub(crate) min_cliff_scale: f32,
    pub(crate) max_cliff_scale: f32,
    pub(crate) anchor_mode_initial: AnchorMode,
    pub(crate) filter_mode_initial: i32,
    /// The `*Repeat` half, plus `TargetCount`/`TargetLength` — read only by the socket chain.
    pub(crate) repeat: cliff_chain::Repeat,
}

/// `max_scale_attempts` and `min_scale_delta`, both static fields.
pub(super) const MAX_SCALE_ATTEMPTS: f32 = 10.0;
pub(super) const MIN_SCALE_DELTA: f32 = 0.1;

pub(crate) struct Output {
    pub(crate) placed: Vec<Placed>,
    pub(crate) counters: Counters,
    pub(crate) seed_out: u32,
    /// Darts thrown. Not `counters.sites`, which counts the same thing — kept separate because the
    /// retry budget is *consumed* by chained placements, so this can end below the budget.
    pub(crate) retries: u64,
    /// The three dart gates, which reject 99.9% of darts between them and so are the whole cost of
    /// this stage. Counted separately because they are not equally priced: the pivot is a map
    /// lookup, the slope test is a `GetNormal`.
    pub(crate) past_pivot: u64,
    pub(crate) past_height: u64,
    pub(crate) past_slope: u64,
}

#[cfg(test)]
mod tests;
