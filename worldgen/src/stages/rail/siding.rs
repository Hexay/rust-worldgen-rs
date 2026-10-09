//! `GenerateRailSiding` — order 55 at both sizes, and a no-op at size 1000, which has no rails.
//!
//! A siding is a passing loop: a stretch of an existing rail copied 5 m to one side, easing out and
//! back in over eight nodes at each end. Unlike Rail Branching it never pathfinds — it builds the
//! costmap, hands it to a `PathFinder` and drops both on the floor. `CreateRailCostmap` takes
//! `ref uint seed` but never reads it, so skipping the dead costmap costs no randomness and no
//! divergence; the two `SeedRandom.Range` draws per candidate are the stage's whole RNG budget.
//!
//! It reads `TerrainMeta.Path.Rails` as Rail Branching left it and appends
//! its sidings, so the scored output is that whole list — the input rails have to survive untouched.

use crate::stagekit::path::{PathInterpolator, PathList};
use crate::math::seed;
use crate::stages::rail::common::{
    self, junction_nodes, node_key, normalize, read_rails, rot_left,
    sign, signed_angle, smooth_step,
};
use crate::unity::quat::rot90;
use crate::stagekit::{StageCtx, StageOut};
use crate::unity::{self, UP};

/// Squared minimum separation from another rail: a node within 16 m of a different rail is a
/// junction, and a siding may not run through one.
const JUNCTION_SPACING_SQR: f32 = 256.0;

/// How far the siding is offset from the rail it parallels.
const OFFSET: f32 = 5.0;

pub(crate) fn run(ctx: &StageCtx) -> Result<StageOut, String> {
    let sampler = ctx.input.sampler(Default::default(), true);
    let mut placement =
        ctx.input.placement.clone().unwrap_or_else(|| vec![false; ctx.terrain.splat_len()]);
    let mut seed = ctx.seed;

    let min = unity::round_to_int(40.0);
    let max = unity::round_to_int(53.333332);
    let min2 = unity::round_to_int(13.333333);
    let max2 = unity::round_to_int(20.0);

    let rails = read_rails(ctx)?;
    let junctions = junction_nodes(&rails, JUNCTION_SPACING_SQR);
    let mut added: Vec<PathList> = Vec::new();

    for rail in &rails {
        let points = &rail.path.points;
        let tangents = &rail.path.tangents;
        if tangents.len() != points.len() {
            return Err(format!("{} has {} tangents for {} points", rail.name, tangents.len(), points.len()));
        }
        let first = 1 + 16;
        let last = points.len() as i32 - 1 - 1 - 16;

        let mut k = first;
        while k <= last {
            // Every path out of the body ends in the `for`'s own `k++`, so the step is accumulated
            // rather than assigned: a rejected candidate advances one node, an accepted one
            // advances past the siding it just built.
            let mut advance = 1;
            let span = seed::range_i32(&mut seed, min2, max2);
            let stride = seed::range_i32(&mut seed, min, max);
            let from_index = k;
            let to_index = k + span;
            if to_index >= last {
                k += advance;
                continue;
            }

            let from_tangent = tangents[from_index as usize];
            let to_tangent = tangents[to_index as usize];
            if from_tangent.angle(to_tangent) > 30.0 {
                k += advance;
                continue;
            }

            let entry = normalize(points[(from_index + 8) as usize] - points[from_index as usize]);
            let exit = normalize(points[to_index as usize] - points[(to_index - 8) as usize]);
            let entry_angle = signed_angle(entry, from_tangent, UP);
            let exit_angle = (0.0f64 - signed_angle(exit, to_tangent, UP) as f64) as f32;
            if sign(entry_angle) != sign(exit_angle)
                || entry_angle.abs() > 60.0
                || exit_angle.abs() > 60.0
            {
                k += advance;
                continue;
            }

            let rotation = if entry_angle > 0.0 { rot90() } else { rot_left() };
            let mut nodes = Vec::new();
            for index in (from_index - 8)..=(to_index + 8) {
                let mut node = points[index as usize];
                if junctions.contains(&node_key(node)) {
                    nodes.clear();
                    break;
                }
                let side = rotation.rotate(tangents[index as usize]);
                let offset = if index < from_index + 8 {
                    let t = unity::inverse_lerp(
                        (from_index - 8) as f32,
                        from_index as f32,
                        index as f32,
                    );
                    smooth_step(0.0, 1.0, t) * OFFSET
                } else if index > to_index - 8 {
                    let t = unity::inverse_lerp(
                        (to_index + 8) as f32,
                        to_index as f32,
                        index as f32,
                    );
                    smooth_step(0.0, 1.0, t) * OFFSET
                } else {
                    OFFSET
                };
                node = node + side * offset;
                nodes.push(node);
            }

            if nodes.len() >= 2 {
                let name = format!("Rail {}", rails.len() + added.len());
                added.push(common::rail_list(name, PathInterpolator::new(nodes), 2));
                advance += span;
            }
            advance += stride;
            k += advance;
        }
    }

    for siding in &mut added {
        siding.path.resample(7.5);
        siding.path.recalculate_tangents();
        siding.adjust_placement_map(20.0, sampler.terrain, sampler.slerp, &mut placement);
    }

    let mut all = rails;
    all.extend(added);
    Ok(StageOut { placement: Some(placement), paths: vec![("Rail", all)], ..Default::default() })
}

#[cfg(test)]
mod tests;
