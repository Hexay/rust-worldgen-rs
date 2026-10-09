//! `GenerateRailBranching` — order 53 at both sizes, and a no-op at size 1000, which has no rails.
//!
//! A branch is a shortcut: two points 40 to 120 nodes apart on the same rail, joined by an A* run
//! across the rail costmap and stitched back into the rail with eight nodes of the original at each
//! end, splayed sideways so the join reads as a switch rather than a kink.
//!
//! Nearly every candidate is rejected — by the tangent angle, by a junction with another rail, by
//! the pathfinder, by the entry and exit angles disagreeing in sign, or by the branch crossing back
//! out of blocked terrain it had already entered.
//!
//! `TerrainPath.CreateRailCostmap` takes `ref uint seed` and never reads it, so the stage's whole
//! RNG budget is the two `SeedRandom.Range` draws at the top of each candidate.

use crate::stagekit::path::{PathInterpolator, PathList};
use crate::math::seed;
use crate::stagekit::pathfinder::{grid_point, PathFinder};
use crate::stages::rail::common::{
    self, junction_nodes, node_key, normalize, read_rails, sign, signed_angle, smooth_step,
    smoothen_filtered,
};
use crate::stages::rail::junction::try_align_branch;
use crate::stages::rail::ring::costmap;
use crate::unity::quat::rot90;
use crate::stagekit::{StageCtx, StageOut};
use crate::unity::{self, v3, Vec3, UP};

/// Squared minimum separation from another rail: a node within 120 m of a different rail is a
/// junction, and a branch may not start or end at one.
const JUNCTION_SPACING_SQR: f32 = 14400.0;

const MAX_DEPTH: i32 = 250000;

/// How many rail nodes of the original are kept at each end of the branch, and the width of the
/// sideways splay applied over twice that many.
const STITCH: i32 = 8;

/// A branch that passed the first loop, with the parent nodes its two ends attach to:
/// `(pathList, path, num6 + 1 - 8, num7 + 8 - 1)`.
struct Candidate {
    list: PathList,
    parent: usize,
    start: i32,
    end: i32,
}

pub(crate) fn run(ctx: &StageCtx) -> Result<StageOut, String> {
    let sampler = ctx.input.sampler(Default::default(), true);
    let mut placement =
        ctx.input.placement.clone().unwrap_or_else(|| vec![false; ctx.terrain.splat_len()]);
    let mut seed = ctx.seed;

    let min = unity::round_to_int(40.0);
    let max = unity::round_to_int(53.333332);
    let min2 = unity::round_to_int(40.0);
    let max2 = unity::round_to_int(120.0);

    let rails = read_rails(ctx)?;
    if rails.is_empty() {
        // Size 1000 has no rails, so the stage runs, takes real time and writes nothing. Building
        // the costmap here would be six hundred thousand slope samples for an empty loop.
        return Ok(StageOut {
            placement: Some(placement),
            paths: vec![("Rail", rails)],
            ..Default::default()
        });
    }

    let res = costmap::resolution(sampler.terrain.size);
    let mut finder = PathFinder::new(costmap::rail(&sampler), res);
    // A monument's rail connector makes the ten cells around it unwalkable, which is the only thing
    // stopping a branch from cutting across a trainyard. The connectors are not in the boundary
    // capture — see `common::rail_connect_points`, which needs `MAPX_MONUMENTS` for a capture.
    finder.push_points_additional = common::rail_connect_points(ctx, &sampler, res)?;
    if !finder.push_points_additional.is_empty() {
        finder.push_distance = 10;
        finder.push_multiplier = i32::MAX;
    }

    let junctions = junction_nodes(&rails, JUNCTION_SPACING_SQR);
    let mut added: Vec<Candidate> = Vec::new();

    for (parent, rail) in rails.iter().enumerate() {
        let points = &rail.path.points;
        let tangents = &rail.path.tangents;
        if tangents.len() != points.len() {
            return Err(format!(
                "{} has {} tangents for {} points",
                rail.name,
                tangents.len(),
                points.len()
            ));
        }
        let count = points.len() as i32;
        let first = 1 + STITCH;
        let last = count - 1 - 1 - STITCH;

        let mut l = first;
        while l <= last {
            // As in the C#, `l` carries the `for`'s own increment plus whatever the body adds; the
            // stride is applied *before* the pathfind, so even a failed A* costs a jump forward.
            let mut cursor = l;
            let span = seed::range_i32(&mut seed, min2, max2);
            let stride = seed::range_i32(&mut seed, min, max);
            let from_index = cursor;
            let to_index = cursor + span;
            if to_index >= last {
                l = cursor + 1;
                continue;
            }
            if tangents[from_index as usize].angle(tangents[to_index as usize]) > 30.0 {
                l = cursor + 1;
                continue;
            }
            let from_point = points[from_index as usize];
            let to_point = points[to_index as usize];
            if junctions.contains(&node_key(from_point))
                || junctions.contains(&node_key(to_point))
            {
                l = cursor + 1;
                continue;
            }

            let start = grid_point(&sampler, from_point, res);
            let end = grid_point(&sampler, to_point, res);
            cursor += stride;

            // Nothing outlives one search here, so the arena is dropped rather than left to grow.
            finder.nodes.clear();
            let Some(head) = finder.find_path(start, end, MAX_DEPTH) else {
                l = cursor + 1;
                continue;
            };
            let chain = finder.chain_points(head);
            // The game trims the chain to `node.next .. second-to-last` before using it, so a chain
            // of fewer than four nodes leaves either end null and is thrown away.
            if chain.len() < 3 {
                l = cursor + 1;
                continue;
            }
            let interior = &chain[1..chain.len() - 1];

            let mut branch: Vec<Vec3> = Vec::new();
            for m in 0..STITCH {
                branch.push(points[(from_index + m + 1 - STITCH) as usize]);
            }
            for node in interior {
                let norm_x = (node.x as f32 + 0.5) / res as f32;
                let norm_z = (node.y as f32 + 0.5) / res as f32;
                let x = crate::terrain::sample::denormalize_x(sampler.terrain, norm_x);
                let z = crate::terrain::sample::denormalize_z(sampler.terrain, norm_z);
                let y = unity::max(sampler.get_height_norm(norm_x, norm_z), 1.0);
                branch.push(v3(x, y, z));
            }
            for m in 0..STITCH {
                branch.push(points[(to_index + m) as usize]);
            }

            let tail = branch.len() - 1 - STITCH as usize;
            if branch.len() < STITCH as usize + 17 {
                return Err(format!(
                    "branch of {} nodes is too short to read its entry and exit tangents",
                    branch.len()
                ));
            }
            let branch_entry = normalize(branch[STITCH as usize + 16] - branch[STITCH as usize]);
            let branch_exit = normalize(branch[tail] - branch[tail - 16]);
            let rail_entry =
                normalize(points[(from_index + 16) as usize] - points[from_index as usize]);
            let rail_exit = normalize(
                points[to_index as usize]
                    - points[((to_index - 16 + count) % count) as usize],
            );
            let entry_angle = signed_angle(rail_entry, branch_entry, UP);
            let exit_angle = (0.0f64 - signed_angle(rail_exit, branch_exit, UP) as f64) as f32;
            if sign(entry_angle) != sign(exit_angle)
                || entry_angle.abs() > 60.0
                || exit_angle.abs() > 60.0
            {
                l = cursor + 1;
                continue;
            }

            let mut entry_side = rot90().rotate(rail_entry);
            let mut exit_side = rot90().rotate(rail_exit);
            if entry_angle < 0.0 {
                entry_side = -entry_side;
            }
            if exit_angle < 0.0 {
                exit_side = -exit_side;
            }
            for n in 0..16 {
                let head = n as usize;
                let foot = branch.len() - n as usize - 1;
                let t = unity::inverse_lerp(0.0, 8.0, n as f32);
                let splay = smooth_step(0.0, 2.0, t) * 4.0;
                branch[head] = branch[head] + entry_side * splay;
                branch[foot] = branch[foot] + exit_side * splay;
            }

            // The branch must not leave blocked ground once it has entered it: a segment that goes
            // clear, then blocked, then clear again is crossing a monument rather than reaching it.
            let mut left_start = false;
            let mut entered_block = false;
            let mut discarded = false;
            for node in &branch {
                let blocked = sampler
                    .get_blocked_norm(sampler.normalize_x(node.x), sampler.normalize_z(node.z));
                if !entered_block && !left_start && !blocked {
                    left_start = true;
                }
                if left_start && !entered_block && blocked {
                    entered_block = true;
                }
                if left_start && entered_block && !blocked {
                    discarded = true;
                    break;
                }
            }

            if !discarded {
                if branch.len() >= 2 {
                    let name = format!("Rail {}", rails.len() + added.len());
                    let path = PathInterpolator::new(branch);
                    added.push(Candidate {
                        list: common::rail_list(name, path, 1),
                        parent,
                        start: from_index + 1 - STITCH,
                        end: to_index + STITCH - 1,
                    });
                }
                cursor += span;
            }
            l = cursor + 1;
        }
    }

    // Names were taken in the loop above, so a dropped branch leaves a gap in the numbering.
    let mut kept = Vec::new();
    for Candidate { list: mut branch, parent, start, end } in added {
        let last_index = branch.path.points.len() as i32 - 1;
        let filter = move |i: i32| {
            let a = unity::inverse_lerp(0.0, 8.0, i as f32);
            let b = unity::inverse_lerp(last_index as f32, (last_index - 8) as f32, i as f32);
            smooth_step(0.0, 1.0, unity::min(a, b))
        };
        smoothen_filtered(&mut branch.path, 32, v3(1.0, 0.0, 1.0), &filter);
        smoothen_filtered(&mut branch.path, 64, v3(0.0, 1.0, 0.0), &filter);
        branch.path.resample(7.5);
        if try_align_branch(&mut branch.path, &rails[parent].path, start, end, 4.0) {
            branch.adjust_placement_map(20.0, sampler.terrain, sampler.slerp, &mut placement);
            kept.push(branch);
        }
    }

    let mut all = rails;
    all.extend(kept);
    Ok(StageOut { placement: Some(placement), paths: vec![("Rail", all)], ..Default::default() })
}

#[cfg(test)]
mod tests;
