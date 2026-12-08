//! `GenerateRailTerrain` — order 57 at both sizes. Flattens the terrain under the rail network.
//!
//! Eight loops of "pull the nodes down onto the terrain, smooth them, then carve the terrain up to
//! meet them". The two halves converge on each other: the height map moves toward the rails and the
//! rails move toward the height map, with `fademax` shrinking from 1 to 0.125 as the loop counter
//! rises so the last passes only polish.
//!
//! Two topology bits steer everything. `SmoothenFilter` damps the vertical smoothing to 10% over
//! river cells and 30% over lake cells, so a bridge deck keeps its profile; `AdjustTerrainFade`
//! collapses the carve's outer fade to `fademin` over the same cells, so the banks are not dragged
//! into the water. A final forward pass re-reads the finished height under every node — which is
//! why the `-out` snapshot's `paths.bin` differs from the `-in` one.
//!
//! A no-op at size 1000, which has no rails. Bit-exactness depends on the river mesh colliders —
//! see [`crate::stagekit::water_colliders`].

use crate::stagekit::path::PathList;
use crate::terrain::sample::{self, Sampler};
use crate::stagekit::{StageCtx, StageOut};
use crate::stagekit::terrain_carve::{self, HeightMap};
use crate::stagekit::water_colliders::{self, WaterColliders};
use crate::unity::{inverse_lerp, lerp, max, smooth_step, Vec3, UP};
use crate::{terrain::native, unity::slerp};

const SMOOTHEN_LOOPS: usize = 8;
const SMOOTHEN_Y: usize = 8;
const TRANSITION_STEPS: f32 = 8.0;

const RIVER: i32 = 0x4000;
const LAKE: i32 = 0x8000;
const WATER: i32 = RIVER | LAKE;

pub(crate) fn run(ctx: &StageCtx) -> Result<StageOut, String> {
    let native = native::RustNative::load(ctx.dll)?;
    let noise = terrain_carve::simplex_unsigned(&native);

    let mut rails = ctx.paths_of("Rail")?;
    let mut map = HeightMap::new(ctx.terrain, &ctx.input.height);
    let topology = ctx.input.sampler(slerp::Model::default(), false);

    // The rails' only off-boundary input; see `water_under`.
    let water = water_colliders::from_trace(ctx)?;

    let on_water = water_nodes(&topology, &rails);
    if on_water > 0 {
        crate::say!("  note      {on_water} rail nodes sit on river/lake topology (raycast branch)");
    }

    let model = slerp::Model::default();
    for loop_index in 0..SMOOTHEN_LOOPS {
        for rail in rails.iter_mut().rev() {
            let start = rail.start;
            for index in 0..rail.path.points.len() {
                let mut node = rail.path.points[index];
                let mut height = terrain_carve::sampler(&map, ctx.input).get_height(node);
                if let Some(surface) = water_under(&water, &topology, node) {
                    height = max(height, surface + 2.0);
                }
                node.y = if start {
                    smooth_step(node.y, height, smoothen_filter(&topology, start, &rail.path.points, index))
                } else {
                    height
                };
                rail.path.points[index] = node;
            }
            let filter = |points: &[Vec3], index: usize| smoothen_filter(&topology, start, points, index);
            rail.path.smoothen_filtered(SMOOTHEN_Y, UP, Some(&filter));
            rail.path.recalculate_tangents();
        }

        let fade_max = inverse_lerp(TRANSITION_STEPS, 0.0, loop_index as f32);
        let cells = (ctx.input.topology.as_slice(), ctx.terrain.splat_res);
        for rail in rails.iter().rev() {
            map.push();
            terrain_carve::adjust_terrain_height(
                &mut map,
                &ctx.par,
                rail,
                &|_, _| 1.0,
                &|xn, zn| lerp(0.125, fade_max, adjust_terrain_fade(cells, xn, zn)),
                false,
                &noise,
                model,
            );
            map.pop();
        }
    }

    // Forward, unlike every loop above, and with no water-collider clamp: the nodes are simply
    // re-seated on the terrain the carve left behind.
    for rail in rails.iter_mut() {
        let start = rail.start;
        for index in 0..rail.path.points.len() {
            let mut node = rail.path.points[index];
            let height = terrain_carve::sampler(&map, ctx.input).get_height(node);
            node.y = if start {
                smooth_step(node.y, height, smoothen_filter(&topology, start, &rail.path.points, index))
            } else {
                height
            };
            rail.path.points[index] = node;
        }
        rail.path.recalculate_tangents();
    }

    // See the same note in `river::terrain`: no rails means no `paths.json` to score against.
    let paths = if rails.is_empty() { Vec::new() } else { vec![("Rail", rails)] };
    Ok(StageOut { height: Some(map.into_height()), paths, ..Default::default() })
}

/// `WaterLevel.RaycastWaterColliders(node)`, gated by the topology test that guards the call site.
///
/// The mask is `0xC000` — either bit sends the node through the raycast, and the raycast itself
/// does not care which: it answers with whatever layer-4 geometry is over the node, which by order
/// 57 is the river meshes and nothing else. A lake with no river mesh over it therefore misses and
/// falls back to `WaterSystem.OceanLevel` inside [`WaterColliders::raycast`], not here.
fn water_under(water: &WaterColliders, topology: &Sampler, node: Vec3) -> Option<f32> {
    ((topology.get_topology(node) & WATER) != 0).then(|| water.raycast(node))
}

/// `GenerateRailTerrain.SmoothenFilter` — how hard a node may be smoothed toward its neighbours.
/// The `Start` ramp lets a branch leave its junction at the junction's own height.
fn smoothen_filter(topology: &Sampler, start: bool, points: &[Vec3], index: usize) -> f32 {
    let ramp = if start {
        smooth_step(0.0, 1.0, inverse_lerp(0.0, TRANSITION_STEPS, index as f32))
    } else {
        1.0
    };
    match topology.get_topology(points[index]) {
        t if (t & RIVER) != 0 => 0.1 * ramp,
        t if (t & LAKE) != 0 => 0.3 * ramp,
        _ => ramp,
    }
}

/// `GenerateRailTerrain.AdjustTerrainFade` — the `t` of the carve's outer-fade lerp, so 0 over a
/// river pins the fade at `fademin` and 1 over dry land gives it the full `fademax`.
///
/// Takes the topology map and its resolution rather than a `Sampler`, which is `!Sync` and the
/// carve calls this from its workers; the read is `Sampler::get_topology_norm`'s.
pub(super) fn adjust_terrain_fade((topology, res): (&[i32], i32), norm_x: f32, norm_z: f32) -> f32 {
    match topology[(sample::index(norm_z, res) * res + sample::index(norm_x, res)) as usize] {
        t if (t & RIVER) != 0 => 0.0,
        t if (t & LAKE) != 0 => 0.5,
        _ => 1.0,
    }
}

/// Exposed for the diagnostic in `tests.rs`: how many rail nodes sit on water topology, and so
/// depend on `WaterLevel.RaycastWaterColliders` rather than on the height map alone.
pub(crate) fn water_nodes(topology: &Sampler, rails: &[PathList]) -> usize {
    rails
        .iter()
        .flat_map(|rail| rail.path.points.iter())
        .filter(|node| (topology.get_topology(**node) & WATER) != 0)
        .count()
}

#[cfg(test)]
mod tests;
