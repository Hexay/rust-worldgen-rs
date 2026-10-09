//! Phase 7 — the rail-replacement filter, which runs only where `TerrainMeta.Path.Rails` is
//! non-empty and so is unreachable at size 1000.
//!
//! Two cells of the finished lattice are swapped for a surface-reaching prefab out of the upwards
//! folder, chosen from every candidate that clears the gates and is at least 200 m from a rail, in
//! ascending rounded distance, with a 1500 m exclusion around each pick.
//!
//! <!-- spec: Assembly-CSharp/GenerateDungeonGrid#Process @ ad75c50b4e0c -->
//!
//! This is the `Rails.Count > 0` block near the end of `GenerateDungeonGrid.Process`. It walks the
//! grid first index outermost and, for each cell flagged `Replaceable`, tries every upwards prefab whose four
//! link flags equal the cell's. A candidate must pass the underground placement test, then the
//! terrain checks, then the terrain filters, all at identity rotation and unit scale. Its world
//! position is the cell centre plus the prefab's `MonumentInfo` offset when it has one; that
//! position must be at least 1 m up and is what the rail distance and the exclusion radius measure.
//! The list is shuffled, then sorted by rounded distance, and the head is taken at most twice.
//!
//! Three places where the obvious spelling is a different algorithm:
//!
//! 1. **`Sort` is unstable and that is load-bearing.** `distance` is a rounded integer, so ties are
//!    common, and the `Shuffle` just before it exists only because the sort does not preserve
//!    input order. [`crate::math::introsort`] transcribes .NET's; `sort_by` would undo the shuffle.
//! 2. **`Distance2D` narrows before the root** (build 25675327; it was `Vector3.Distance`). The
//!    two differ by an ulp on ordinary inputs, and this value is rounded to an integer that the
//!    sort orders on. See [`distance_2d`].
//! 3. **The candidate array is not shuffled.** Every other candidate loop in this stage draws or
//!    shuffles; this one walks `array3` in load order and takes every match, so the seed stream is
//!    untouched until the single `Shuffle` at the end.
//!
//! The 200 m and 1500 m tests are both written as negated `<`, which is how a NaN distance would
//! reach the list. Kept literally rather than flipped to `>=`.

use crate::prefab::terrain_checks::{self};
use crate::math::introsort;
use crate::stagekit::path::PathList;
use crate::prefab::order;
use crate::unity::quat::IDENTITY;
use crate::terrain::sample::Sampler;
use crate::unity::{distance_2d, round_to_int, Vec3};
use crate::prefab::envvolume::Scene;

use crate::stagekit::dungeon::grid_dump::MonumentInfo;
use super::lattice::Lattice;
use super::{predicates, ONE};

/// `PrefabReplacement`. `Copy` because the C# is a struct and `list8[0]` is read out by value
/// before `RemoveAll` runs against it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Replacement {
    pub(crate) grid: (i32, i32),
    pub(crate) world_position: Vec3,
    pub(crate) distance: i32,
    pub(crate) prefab: usize,
}

/// Runs the filter and rewrites the lattice in place. Returns the replacements made, in the order
/// they were made — at most two, and fewer when the exclusion empties the list.
#[allow(clippy::too_many_arguments)]
pub(crate) fn replace_for_rails(
    lattice: &mut Lattice,
    upwards: &[usize],
    rails: &[PathList],
    offset: Vec3,
    sampler: &Sampler,
    scene: &Scene,
    link_transition: f32,
    seed: &mut u32,
) -> Result<Vec<Replacement>, String> {
    let mut list = candidates(lattice, upwards, rails, offset, sampler, scene, link_transition)?;

    order::shuffle(&mut list, seed);
    introsort::sort_by(&mut list, |a, b| a.distance.cmp(&b.distance));

    let mut made = Vec::new();
    let mut budget = 2;
    while budget > 0 && !list.is_empty() {
        budget -= 1;
        let chosen = list[0];
        lattice.set_cell(chosen.grid.0, chosen.grid.1, chosen.prefab);
        made.push(chosen);
        list.retain(|a| !((a.world_position - chosen.world_position).magnitude() < 1500.0));
    }
    Ok(made)
}

#[allow(clippy::too_many_arguments)]
fn candidates(
    lattice: &Lattice,
    upwards: &[usize],
    rails: &[PathList],
    offset: Vec3,
    sampler: &Sampler,
    scene: &Scene,
    link_transition: f32,
) -> Result<Vec<Replacement>, String> {
    let mut list = Vec::new();
    let count = lattice.count();
    for x in 0..count {
        for y in 0..count {
            let Some(occupant) = lattice.cell(x, y).and_then(|p| p.cell.clone()) else { continue };
            if !occupant.replaceable {
                continue;
            }
            let at = lattice.grid.grid_to_world(x, y) + offset;
            for &index in upwards {
                let candidate = &lattice.prefabs[index];
                let Some(cell) = candidate.cell.as_ref() else { continue };
                if cell.north != occupant.north
                    || cell.south != occupant.south
                    || cell.west != occupant.west
                    || cell.east != occupant.east
                {
                    continue;
                }
                if !predicates::is_valid_prefab_placement(
                    sampler,
                    scene,
                    &candidate.env_volumes,
                    link_transition,
                    at,
                    IDENTITY,
                    ONE,
                    predicates::UNDERGROUND,
                )? {
                    continue;
                }
                if !terrain_checks::apply_terrain_checks(
                    &candidate.terrain_checks, sampler, at, IDENTITY, ONE, None,
                ) {
                    continue;
                }
                if !terrain_checks::apply_terrain_filters(
                    &candidate.terrain_filters, sampler, at, IDENTITY, ONE, None,
                ) {
                    continue;
                }

                let world = match candidate.monument_info {
                    MonumentInfo::Uncaptured => return Err(uncaptured(&candidate.name)),
                    MonumentInfo::Absent => at,
                    MonumentInfo::At(local) => at + local,
                };
                if world.y < 1.0 {
                    continue;
                }
                let distance = distance_to_above_ground_rail(rails, world);
                if distance < 200.0 {
                    continue;
                }
                list.push(Replacement {
                    grid: (x, y),
                    world_position: world,
                    distance: round_to_int(distance),
                    prefab: index,
                });
            }
        }
    }
    Ok(list)
}

/// `GetDistanceToAboveGroundRail` — the nearest point of any rail path, in the XZ plane. Despite
/// the name it walks `TerrainMeta.Path.Rails` as it stands *now*, which at order 49 is the ring
/// alone; the layout, branching and siding stages all run later.
fn distance_to_above_ground_rail(rails: &[PathList], pos: Vec3) -> f32 {
    let mut nearest = f32::MAX;
    for rail in rails {
        for point in &rail.path.points {
            let d = distance_2d(*point, pos);
            // `Mathf.Min(a, b)` is `a < b ? a : b`, which keeps `b` on a NaN `a`; `f32::min` would
            // discard it.
            nearest = if d < nearest { d } else { nearest };
        }
    }
    nearest
}

pub(super) fn uncaptured(name: &str) -> String {
    format!(
        "{name}: dungeonrules.json has no `monumentInfo` key, so the MonumentInfo offset phase 7 \
         adds to every candidate position is unknown. Absent-and-null and never-captured are \
         different answers here — the offset feeds both the `y < 1` gate and the rail distance — so \
         this refuses rather than assuming zero. Re-capture with MAPX_DUNGEON_DUMP=1 on a probe \
         carrying probe/DungeonDump.cs::MonumentInfoPosition."
    )
}
