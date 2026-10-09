//! `PlaceCliffsUniform.Process` — the same grid scatter as [`crate::stages::decor::uniform`], run at eight
//! resolutions, with a 112-orientation search per prefab per surviving site.
//!
//! Two instances: `decor/cliff_hills` (order 113) and `decor/hill_cliffs_small` (order 115).
//!
//! Three things differ from `PlaceDecorUniform` and all three matter:
//!
//! - **The outer loop.** `for (num3 = 128; num3 > 0; num3 /= 2)` walks the map eight times at
//!   `ObjectDistance * num3`, coarse to fine. Sites are revisited; the map writes from the coarse
//!   passes are what stop the fine ones piling cliffs on top of each other.
//! - **Only three draws per site**, not four — there is no `GetRandom`. Every prefab is tried, in
//!   sorted order, until one places.
//! - **`ArrayEx.BubbleSort` runs on every site**, before the pivot filter and so before the
//!   `continue`. It sorts by priority then `SpawnedCount`, and `SpawnedCount` only changes on a
//!   placement. See [`crate::stagekit::placer::bubble_sort`]: the
//!   sort is skipped when the keys have not changed, which is exactly equivalent because a stable
//!   insertion sort over an already-ordered array performs no writes.
//!
//! The orientation search keeps the **highest** surviving `pos.y`, and ties go to the first found —
//! `!flag || position2.y < pos2.y` is a strict `<`, so an equal y does not replace the incumbent.
//!
//! The searches are the cost, and [`speculate`] runs them ahead of the walk when [`safety`] proves
//! the rules let an entry survive placements; [`walk::Walk::visit`] alone is the reference walk.

use crate::runtime::par::Par;
use crate::stagekit::placer::{Counters, Placed, Prefab};
use crate::unity::quat::Quat;
use crate::unity::slerp;
use crate::prefab::spawnfilter::SpawnFilter;
use crate::prefab::terrainanchor::AnchorMode;
use crate::prefab::terrainfootprint::Footprint;
use crate::terrain::context::Context;

mod safety;
mod search;
mod speculate;
mod stage;
mod walk;

pub(crate) use stage::run;

/// `min/max/delta_rotation_z` and `_x`. Static fields, so the same for every instance.
const ROTATION_Z: [i32; 4] = [0, 4, 8, 12];
const ROTATION_X: [i32; 7] = [0, 2, 4, 6, 8, 10, 12];

/// The 112 `Quaternion.Euler` candidates the orientation search tries, in the order the four nested
/// loops visit them. Their arguments are loop constants — no site, prefab or sampler reaches them —
/// so the table is built once per stage rather than per surviving site. `black_box` keeps LLVM from
/// folding the half-angle trig in double precision; see the gotcha in [`crate::unity::quat`].
///
/// Only 91 are distinct: `k == 0` and `j == 0` make the sign flips `(m * k)` / `(l * j)` the same
/// integer. Each turn carries the index of its first identical twin, which the search reuses — an
/// identical rotation passes the same gates, and an equal `y` never displaces the incumbent under
/// the search's strict `<`.
fn orientations() -> Vec<(Quat, Option<usize>)> {
    let mut args: Vec<(i32, i32)> = Vec::with_capacity(ROTATION_Z.len() * ROTATION_X.len() * 4);
    let mut out = Vec::with_capacity(args.capacity());
    for &j in &ROTATION_Z {
        for &k in &ROTATION_X {
            for l in [-1, 1] {
                for m in [-1, 1] {
                    let twin = args.iter().position(|&a| a == (m * k, l * j));
                    args.push((m * k, l * j));
                    let x = std::hint::black_box((m * k) as f32);
                    let z = std::hint::black_box((l * j) as f32);
                    out.push((Quat::euler(x, 0.0, z), twin));
                }
            }
        }
    }
    out
}

/// The stage's own scene fields.
pub(crate) struct Instance {
    pub(crate) filter: SpawnFilter,
    pub(crate) object_distance: f32,
    pub(crate) object_dithering: f32,
    pub(crate) anchor_mode: AnchorMode,
    pub(crate) filter_mode: i32,
}

/// How the walk runs. Both give identical output; `Serial` is the reference.
#[derive(Clone, Copy)]
pub(crate) enum Mode {
    Serial,
    Speculative(Par),
}

pub(crate) struct Output {
    pub(crate) placed: Vec<Placed>,
    pub(crate) counters: Counters,
    pub(crate) seed_out: u32,
    /// How many sites reached the sort with unchanged keys, i.e. how many `BubbleSort` calls the
    /// hoist skipped. Reported rather than silently dropped — a claim of equivalence should come
    /// with the count it applies to.
    pub(crate) sorts_skipped: u64,
    /// `Err` with the reason when [`safety`] refused speculation and the walk ran serially.
    pub(crate) speculated: Result<(), String>,
    pub(crate) speculation: Speculation,
}

/// What the speculative walk did with the entries it computed ahead.
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Speculation {
    pub(crate) past_pivot: u64,
    /// Recomputed because a fill since their batch began overlapped their read box.
    pub(crate) stale: u64,
    /// Computed inline because the batch-start order did not reach them.
    pub(crate) missing: u64,
    /// Computed ahead and never consumed.
    pub(crate) wasted: u64,
}

impl Output {
    fn new(seed: u32) -> Output {
        Output {
            placed: Vec::new(),
            counters: Counters::default(),
            seed_out: seed,
            sorts_skipped: 0,
            speculated: Err("serial walk requested".into()),
            speculation: Speculation::default(),
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn place(
    context: &mut Context,
    slerp: slerp::Model,
    wide_normals: bool,
    instance: &Instance,
    prefabs: &[Prefab],
    // One entry per prefab, `None` where it carries no `TerrainFootprint`; an empty slice means none
    // does.
    footprints: &[Option<Footprint>],
    mut seed: u32,
    world_seed: u32,
    mode: Mode,
) -> Result<Output, String> {
    if prefabs.is_empty() {
        return Ok(Output::new(seed));
    }
    crate::stagekit::placer::require_ported(prefabs)?;

    let searcher = search::Searcher {
        slerp,
        wide_normals,
        instance,
        prefabs,
        footprints,
        turns: orientations(),
        world_seed,
        reach: prefabs.iter().map(search::reach).collect(),
    };
    let mut walk = walk::Walk::new(&searcher, seed);
    let grid = walk::Grid::new(context, instance.object_distance);
    let dither = instance.object_dithering;
    let speculated = match mode {
        Mode::Serial => Err("serial walk requested".into()),
        Mode::Speculative(par) => safety::check(instance, prefabs).map(|()| par),
    };
    match speculated {
        Ok(par) => speculate::run(&mut walk, context, grid, &mut seed, dither, par),
        Err(_) => {
            for point in grid {
                let site = walk::draw(context, &mut seed, dither, point);
                walk.visit(context, &site, None);
            }
        }
    }

    let mut out = walk.out;
    out.speculated = speculated.map(|_| ());
    out.seed_out = seed;
    Ok(out)
}

#[cfg(test)]
mod tests;
