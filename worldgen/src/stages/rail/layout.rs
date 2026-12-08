//! `GenerateRailLayout` — the spur from every monument's rail connector to the ring the rail stages
//! already laid down.
//!
//! Shape, and where it differs from [`crate::stages::road::layout`]: roads pathfind monument-to-monument and
//! decide as they go which pair to join, so the search is undirected and the bookkeeping is most of
//! the stage. Rails always run *to* the existing network, one connector at a time, so the search is
//! directed and single-source. What is intricate here is instead the two ends of each spur — a
//! forward walk out of the connector before the search starts, and an eight-point taper that curves
//! the spur onto the rail it joins. Since build 25675327 [`crate::stages::rail::junction`] then reshapes the
//! spur's tail onto that rail, and separates the entrances of a two-connector monument.
//!
//! Claimed output is the `"Rail"` path list and `placement`.
//!
//! Point 0 of a spur is its connector's world position verbatim. Unity's `Transform.position`
//! composes *local* transforms up the ancestor chain (the entrance is parented under the
//! `GenerateDungeonGrid` tunnel network), so composing the prefab's root-relative triple misses the
//! last bits — `connects::read` prefers the recorded `$worldPosition`/`$worldForward`. Captures
//! without that field fall back to the composed spelling and cannot be exact.

mod junction;
#[cfg(test)]
mod tests;

use junction::{block, rail_connects, taper, Taper};

use crate::stagekit::path::{PathInterpolator, PathList};
use crate::stagekit::path::dump::Procgen;
use crate::terrain::sample::Sampler;
use crate::unity::slerp;
use crate::stagekit::monument::connects::{self, Monument};
use crate::stagekit::pathfinder::{grid_point, PathFinder, Point};
use crate::stages::rail::junction::{try_align_connection, try_separate_entrances};
use crate::stages::rail::ring::costmap;
use crate::stages::rail::common;
use crate::stagekit::{StageCtx, StageOut};
use crate::terrain::sample::denormalize;
use crate::unity::{self, v3, Vec3};

const MAX_DEPTH: i32 = 250000;

pub(crate) fn run(ctx: &StageCtx) -> Result<StageOut, String> {
    let sampler = ctx.input.sampler(slerp::Model::default(), true);
    let cells = ctx.terrain.splat_len();
    let mut placement = ctx.input.placement.clone().unwrap_or_else(|| vec![false; cells]);

    let (prior, chains) = prior_rails(ctx)?;

    let rails = if ctx.inputs.config.above_ground_rails {
        let monuments = connects::read(ctx)?;
        generate(&sampler, &monuments, &prior, &chains, ctx.debug.rail_probe)
    } else {
        Vec::new()
    };
    for rail in &rails {
        rail.adjust_placement_map(20.0, sampler.terrain, sampler.slerp, &mut placement);
    }

    let paths = prior.into_iter().chain(rails).collect();
    Ok(StageOut { placement: Some(placement), paths: vec![("Rail", paths)], ..StageOut::default() })
}

/// The rails already in `TerrainMeta.Path.Rails`, and the `ProcgenStartNode` chains among them.
///
/// The chains are this stage's entire target set: every spur pathfinds *to* one of these cells, and
/// a resampled polyline does not determine the integer cells it came from.
fn prior_rails(ctx: &StageCtx) -> Result<(Vec<PathList>, Vec<Vec<Point>>), String> {
    let entries = crate::stagekit::path::dump::read(ctx.input_dir, "Rail").unwrap_or_default();
    if entries.is_empty() {
        // An absent boundary is not an absent network: under `generate` there is no paths.json, but
        // the ring this run built is in the accumulator. Returning empty would drop it.
        let prior = common::read_rails(ctx)?;
        let chains = prior
            .iter()
            .filter_map(|list| ctx.procgen_of(&list.name))
            .map(|nodes| nodes.into_iter().map(|c| Point { x: c[0], y: c[1] }).collect())
            .collect();
        return Ok((prior, chains));
    }
    let mut chains = Vec::new();
    for entry in &entries {
        match &entry.procgen {
            Procgen::Absent => continue,
            Procgen::Nodes(nodes) => {
                chains.push(nodes.iter().map(|cell| Point { x: cell[0], y: cell[1] }).collect())
            }
            Procgen::Unrecorded => {
                return Err(format!(
                    "{} carries no procgenNodes for {}, so the PathFinder.Node chain every spur \
                     targets is not in the capture; re-capture with a PathDump.cs that writes it",
                    ctx.input_dir.join("paths.json").display(),
                    entry.name
                ))
            }
        }
    }
    Ok((common::read_rails(ctx)?, chains))
}

/// A rail this stage built, kept alongside the `PathFinder.Node` chain it came from —
/// `ProcgenStartNode` is state on the live `PathList` and later spurs read it back as blocked cells.
struct Spur {
    list: PathList,
    chain: Vec<Point>,
}

fn generate(
    sampler: &Sampler,
    monuments: &[Monument],
    prior: &[PathList],
    prior_chains: &[Vec<Point>],
    probe: bool,
) -> Vec<PathList> {
    let res = costmap::resolution(sampler.terrain.size);
    let cost = costmap::rail(sampler);
    let mut finder = PathFinder::new(cost.clone(), res);
    // `pathFinder2` — the fallback search. Its push and blocked sets are never configured, so a
    // spur that cannot reach the network is retried with no monument push and nothing blocked.
    let mut fallback = PathFinder::new(cost, res);

    let targets: Vec<Point> = prior_chains.iter().flatten().copied().collect();
    let mut spurs: Vec<Spur> = Vec::new();

    for monument in monuments {
        finder.push_point = grid_point(sampler, monument.position, res);
        let radius = connects::path_finder_radius(monument, sampler.terrain, res);
        finder.push_radius = radius;
        finder.push_distance = radius;
        finder.push_multiplier = 50000;

        // `int a2 = int.MaxValue` — the previous connector's tangent side, per monument. `None` is
        // the sentinel; the swap dance below is what makes a monument's second spur leave on the
        // opposite side of the rail from its first.
        let mut previous_side: Option<i32> = None;
        // `count`/`flag`: this monument's first spur, and whether any connector entered the rejoin.
        let first_spur = spurs.len();
        let mut rejoin_entered = false;

        let siblings = rail_connects(monument, prior);
        for connect in &siblings {
            finder.push_points_additional.clear();
            finder.blocked_points_additional.clear();

            // The mean of every rail connector on this monument, self included, and the direction
            // out of the monument that this connector faces.
            let mut mean = connect.position;
            for other in &siblings {
                if std::ptr::eq(*other, *connect) {
                    continue;
                }
                finder.push_points_additional.push(grid_point(sampler, other.position, res));
                mean = mean + other.position;
            }
            mean = mean / siblings.len() as f32;
            let outward = if siblings.len() > 1 {
                (connect.position - mean).normalized()
            } else {
                connect.forward
            };

            // Everything this stage has already built is off limits, both as polyline and as the
            // node chain behind it, each rasterised into the L-shaped triple that keeps a diagonal
            // step from slipping between two blocked cells.
            for spur in &spurs {
                let end = grid_point(sampler, spur.list.path.end_point(), res);
                finder.push_points_additional.push(end);
                let mut previous = grid_point(sampler, spur.list.path.start_point(), res);
                for point in &spur.list.path.points {
                    previous = block(&mut finder, grid_point(sampler, *point, res), previous);
                }
                if let Some(&first) = spur.chain.first() {
                    let mut previous = first;
                    for cell in &spur.chain {
                        previous = block(&mut finder, *cell, previous);
                    }
                }
            }

            // Walk out of the connector in 7.5 m steps until the cell under it is both near the
            // network and walkable — up to 8 steps for the first condition and 16 for the second.
            let mut points: Vec<Vec3> = Vec::new();
            let mut world = connect.position;
            let step = connect.forward * 7.5;
            let mut cell = grid_point(sampler, world, res);
            let mut taken = 0;
            while (taken < 8 && finder.heuristic_list(cell, &targets) > 1)
                || (taken < 16 && !finder.is_walkable(cell))
            {
                points.push(world);
                world = world + step;
                cell = grid_point(sampler, world, res);
                taken += 1;
            }
            // `MAPX_RAIL_PROBE=1` — why a spur was not built. Five `continue`s can drop one and the
            // count alone does not say which, so each names itself. Diagnostic only.
            if probe {
                crate::say!(
                    "  rail probe: connect {} of {} at ({:.1}, {:.1}) walkable={} targets={}",
                    siblings.iter().position(|s| std::ptr::eq(*s, *connect)).unwrap_or(0) + 1,
                    siblings.len(),
                    connect.position.x,
                    connect.position.z,
                    finder.is_walkable(cell),
                    targets.len()
                );
            }
            if !finder.is_walkable(cell) {
                if probe {
                    crate::say!("  rail probe:   dropped — the walked-out cell is not walkable");
                }
                continue;
            }

            let mut head = finder.find_path_directed(&[cell], &targets, MAX_DEPTH);
            let mut rejoined = false;
            if head.is_none() && !spurs.is_empty() && previous_side.is_some() {
                let last = &spurs[spurs.len() - 1].list;
                let ends: Vec<Point> =
                    last.path.points.iter().map(|p| grid_point(sampler, *p, res)).collect();
                head = fallback.find_path_directed(&[cell], &ends, MAX_DEPTH);
                rejoined = true;
                rejoin_entered = true;
            }
            let Some(head) = head else {
                if probe {
                    crate::say!("  rail probe:   dropped — no route to the network, rejoin included");
                }
                continue;
            };

            // `node4`/`node5`: the chain minus its first node and minus its last, the latter by
            // severing `node5.next`. What is left is both the spur's cells and its ProcgenStartNode.
            let search = if rejoined { &fallback } else { &finder };
            let walked: Vec<Point> =
                search.chain(head).into_iter().map(|node| search.nodes[node].point).collect();
            let chain: Vec<Point> = if walked.len() > 2 {
                walked[1..walked.len() - 1].to_vec()
            } else {
                Vec::new()
            };

            for cell in &chain {
                let norm_x = (cell.x as f32 + 0.5) / res as f32;
                let norm_z = (cell.y as f32 + 0.5) / res as f32;
                let world = denormalize(sampler.terrain, v3(norm_x, 0.0, norm_z));
                let y = unity::max(sampler.get_height_norm(norm_x, norm_z), 1.0);
                points.push(v3(world.x, y, world.z));
            }
            if points.is_empty() {
                continue;
            }

            let tail = taper(&points, outward, rejoined, prior, &spurs, &mut previous_side);
            let Some(Taper { points: tail, parent, attachment, direction }) = tail else {
                if probe {
                    crate::say!(
                        "  rail probe:   dropped — taper refused (rejoined={rejoined}, {} points)",
                        points.len()
                    );
                }
                continue;
            };
            points.extend(tail);

            if points.len() >= 2 {
                let number = prior.len() + spurs.len();
                let mut rail =
                    common::rail_list(format!("Rail {number}"), PathInterpolator::new(points), 1);
                rail.start = true;
                rail.end = false;
                let max_index = rail.path.default_max_index();
                let filter = move |i: i32| {
                    let a = unity::inverse_lerp(0.0, 8.0, i as f32);
                    let b = unity::inverse_lerp(max_index as f32, (max_index - 8) as f32, i as f32);
                    common::smooth_step(0.0, 1.0, a.min(b))
                };
                common::smoothen_filtered(&mut rail.path, 32, v3(1.0, 0.0, 1.0), &filter);
                common::smoothen_filtered(&mut rail.path, 64, v3(0.0, 1.0, 0.0), &filter);
                rail.path.resample(7.5);
                rail.path.recalculate_tangents();
                let aligned = try_align_connection(&mut rail.path, parent, attachment, direction, 4.0);
                if probe {
                    crate::say!("  rail probe:   {} aligned={aligned} at {attachment}", rail.name);
                }
                spurs.push(Spur { list: rail, chain });
            }
        }
        if siblings.len() == 2 && spurs.len() == first_spur + 2 && !rejoin_entered {
            let (head, tail) = spurs.split_at_mut(first_spur + 1);
            let separated = try_separate_entrances(
                &mut head[first_spur].list.path,
                &mut tail[0].list.path,
                siblings[0].forward,
                siblings[1].forward,
                4.0,
                |p| finder.is_walkable(grid_point(sampler, p, res)),
            );
            if probe {
                crate::say!("  rail probe: entrances separated={separated}");
            }
        }
    }
    spurs.into_iter().map(|spur| spur.list).collect()
}
