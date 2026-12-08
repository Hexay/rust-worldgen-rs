//! Phase 7 — the rail-replacement filter, which runs only where `TerrainMeta.Path.Rails` is
//! non-empty and so is unreachable at size 1000.
//!
//! Two cells of the finished lattice are swapped for a surface-reaching prefab out of the upwards
//! folder, chosen from every candidate that clears the gates and is at least 200 m from a rail, in
//! ascending rounded distance, with a 1500 m exclusion around each pick.
//!
//! <!-- spec: Assembly-CSharp/GenerateDungeonGrid#Process -->
//! ```csharp
//! if (TerrainMeta.Path.Rails.Count > 0)
//! {
//! 	List<PrefabReplacement> list7 = new List<PrefabReplacement>();
//! 	for (int num18 = 0; num18 < grid.CellCount; num18++)
//! 	{
//! 		for (int num19 = 0; num19 < grid.CellCount; num19++)
//! 		{
//! 			Prefab<DungeonGridCell> prefab17 = grid[num18, num19];
//! 			if (prefab17 == null || !prefab17.Component.Replaceable)
//! 			{
//! 				continue;
//! 			}
//! 			Vector2i vector2i2 = new Vector2i(num18, num19);
//! 			Vector3 vector17 = grid.GridToWorldCoords(vector2i2) + zero2;
//! 			Prefab<DungeonGridCell>[] array6 = array3;
//! 			foreach (Prefab<DungeonGridCell> prefab18 in array6)
//! 			{
//! 				if (prefab17.Component.North != prefab18.Component.North || prefab17.Component.South != prefab18.Component.South || prefab17.Component.West != prefab18.Component.West || prefab17.Component.East != prefab18.Component.East || !IsValidPrefabPlacement(prefab18, vector17, Quaternion.identity, Vector3.one, EnvironmentType.Underground) || !prefab18.ApplyTerrainChecks(vector17, Quaternion.identity, Vector3.one) || !prefab18.ApplyTerrainFilters(vector17, Quaternion.identity, Vector3.one))
//! 				{
//! 					continue;
//! 				}
//! 				MonumentInfo componentInChildren6 = prefab18.Object.GetComponentInChildren<MonumentInfo>();
//! 				Vector3 vector18 = vector17;
//! 				if ((bool)componentInChildren6)
//! 				{
//! 					vector18 += componentInChildren6.transform.position;
//! 				}
//! 				if (!(vector18.y < 1f))
//! 				{
//! 					float distanceToAboveGroundRail = GetDistanceToAboveGroundRail(vector18);
//! 					if (!(distanceToAboveGroundRail < 200f))
//! 					{
//! 						PrefabReplacement item = default(PrefabReplacement);
//! 						item.gridPosition = vector2i2;
//! 						item.worldPosition = vector18;
//! 						item.distance = Mathf.RoundToInt(distanceToAboveGroundRail);
//! 						item.prefab = prefab18;
//! 						list7.Add(item);
//! 					}
//! 				}
//! 			}
//! 		}
//! 	}
//! 	list7.Shuffle(ref seed);
//! 	list7.Sort((PrefabReplacement a, PrefabReplacement b) => a.distance.CompareTo(b.distance));
//! 	int num20 = 2;
//! 	while (num20 > 0 && list7.Count > 0)
//! 	{
//! 		PrefabReplacement replacement2 = list7[0];
//! 		if (RampCrossesBlocker(replacement2))
//! 		{
//! 			list7.RemoveAt(0);
//! 			continue;
//! 		}
//! 		num20--;
//! 		grid[replacement2.gridPosition.x, replacement2.gridPosition.y] = replacement2.prefab;
//! 		list7.RemoveAll((PrefabReplacement a) => (a.worldPosition - replacement2.worldPosition).magnitude < 1500f);
//! 	}
//! }
//! ```
//!
//! A pick whose ramp crosses a blocker cell (27148878+) is dropped without spending the budget —
//! see [`super::blockers::Blockers::ramp_crosses`].
//!
//! Three places where the obvious spelling is a different algorithm:
//!
//! 1. **`Sort` is unstable and that is load-bearing.** `distance` is a rounded integer, so ties are
//!    common, and the `Shuffle` on the line above exists only because the sort does not preserve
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

// The quoted body is checked verbatim against ILSpy's output (`decomp:specrot`), tabs included.
#![allow(clippy::tabs_in_doc_comments)]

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
    ramp_crosses_blocker: impl Fn(&Replacement) -> bool,
) -> Result<Vec<Replacement>, String> {
    let mut list = candidates(lattice, upwards, rails, offset, sampler, scene, link_transition)?;

    order::shuffle(&mut list, seed);
    introsort::sort_by(&mut list, |a, b| a.distance.cmp(&b.distance));

    let mut made = Vec::new();
    let mut budget = 2;
    while budget > 0 && !list.is_empty() {
        let chosen = list[0];
        if ramp_crosses_blocker(&chosen) {
            list.remove(0);
            continue;
        }
        budget -= 1;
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
