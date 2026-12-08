//! `GeneratePowerlineLayout` — "Power Line Layout", order 89 at size 1000 and 90 at size 4500.
//!
//! Power lines are not grown like rivers, they are *routed*: the stage builds a coarse cost grid
//! (`World.Size / 7.5` cells a side, so 7.5 m per cell) and runs A* between monuments over it. The
//! route between two monuments is therefore never a straight line — it is the cheapest chain of
//! Moore-neighbour steps, where a cell costs `1 + slope^2 * 10` on open ground, 1000 over a road or
//! rail, 2500 over anything the placement map has claimed, and is impassable over ocean, cliff,
//! lake and the rest of `10683780`.
//!
//! The stage connects a growing *network*, not pairs. `connected` starts empty, so the first
//! `FindPathUndirected` has no source and fails; the game answers that by moving the first
//! monument's connect points into the network unrouted. Every later iteration searches from the
//! whole connected set at once — every node of every route already laid, plus every eighth node of
//! every main road — to the whole unconnected set at once, and the single cheapest of those
//! pairings is the next power line. That is why routes fan out from earlier routes rather than
//! radiating from one hub, and why a segment can start in open country on top of an older line.
//!
//! Three inputs cannot be rebuilt from the maps and are read instead:
//!
//! * `TerrainMeta.Path.Monuments`, from the boundary's `landmarks.json`. `landmarks::read` returns
//!   only the OBBs; this stage needs the prefab *name* and the monument transform, so the file is
//!   parsed here.
//! * the `TerrainPathConnect` children of each monument prefab, which live in the game's asset
//!   bundles. The probe records them as `pathConnects` in `monuments.json` — see [`connects`](endpoints::connects).
//! * `PathList.ProcgenStartNode` on the ring road, a `PathFinder.Node` chain rather than geometry,
//!   which the probe records as `procgenNodes` — see [`main_road_points`].

mod costmap;
mod endpoints;

use std::collections::BTreeMap;
use std::path::Path;

use crate::formats::json::{self, Value};
use crate::stagekit::path::{PathInterpolator, PathList};
use crate::stagekit::path::dump::{self, Procgen};
use crate::terrain::sample;
use crate::stagekit::pathfinder::{grid_point, PathFinder, Point};
use crate::stagekit::{StageCtx, StageOut};
use crate::unity::{v3, Vec3};

use costmap::{costmap, height01, sampler_pair};
use endpoints::power_endpoints;

/// The cost maps sample `GetNormal(normX, normZ)`, which is only reachable through a terrain whose
/// `NormalizeX`/`NormalizeZ` are the identity. Same construction as the cliff stage's, and there is
/// one of it: see [`identity_terrain`] for why the mapping cannot simply be inverted.
use crate::terrain::identity_terrain as costmap_terrain;

const MAX_DEPTH: i32 = 100_000;
/// A route shorter than this is dropped rather than turned into a `PathList`.
const MIN_NODES: usize = 8;

pub(crate) fn run(ctx: &StageCtx) -> Result<StageOut, String> {
    if !ctx.inputs.config.powerlines {
        return Ok(StageOut { paths: vec![("Powerline", Vec::new())], ..Default::default() });
    }
    let res = (ctx.terrain.size as f32 / 7.5) as i32;
    let identity = costmap_terrain(ctx.terrain)?;
    let (sampler, normals) = sampler_pair(ctx.input, ctx.terrain, &identity);

    let costmap = costmap(&sampler, &normals, res);
    let mut finder = PathFinder::new(costmap, res);

    // Absence, not failure, like every other trace-free fallback: the capture wins wherever one
    // exists, because that is what the scored rows were scored against.
    let mut unconnected: Vec<PathNode> = Vec::new();
    let dump = ctx.debug.power_endpoints;
    for (monument, world) in power_endpoints(ctx)? {
        let point = grid_point(&sampler, world, res);
        if dump {
            crate::say!("  ENDPOINT {monument} {} {} {} cell {} {}", world.x, world.y, world.z, point.x, point.y);
        }
        if let Some(node) = finder.find_closest_walkable(point, MAX_DEPTH) {
            unconnected.push(PathNode { monument, node });
        }
    }

    let mut network: Vec<PathNode> = Vec::new();
    let mut seeds: Vec<Point> = main_road_points(ctx)?;
    let mut segments: Vec<(usize, usize)> = Vec::new();

    while !unconnected.is_empty() {
        // The loop terminates only because `absorb` removes at least one node every pass; checked
        // below so a violation errors instead of spinning.
        let before = unconnected.len();
        let ends: Vec<Point> = unconnected.iter().map(|n| finder.nodes[n.node].point).collect();
        let mut starts: Vec<Point> =
            network.iter().map(|n| finder.nodes[n.node].point).collect();
        starts.extend_from_slice(&seeds);

        let Some(found) = finder.find_path_undirected(&starts, &ends, MAX_DEPTH) else {
            // Nothing reaches this monument: it joins the network unrouted, so a later monument may
            // still route to it.
            let monument = unconnected[0].monument;
            absorb(&mut unconnected, &mut network, monument);
            continue;
        };

        let start = found;
        let end = finder.find_end(found);
        segments.push((start, end));

        let (first, last) = (finder.nodes[start].point, finder.nodes[end].point);
        let monument = unconnected
            .iter()
            .find(|n| {
                let p = finder.nodes[n.node].point;
                p == first || p == last
            })
            .map(|n| n.monument)
            .ok_or("routed to a node that belongs to no monument")?;
        absorb(&mut unconnected, &mut network, monument);

        let mut count = 1;
        let mut walk = Some(found);
        while let Some(node) = walk {
            if count % 8 == 0 {
                seeds.push(finder.nodes[node].point);
            }
            count += 1;
            walk = finder.nodes[node].next;
        }
        if unconnected.len() >= before {
            return Err(format!(
                "the powerline layout made no progress: {before} monument node(s) unconnected \
                 before the pass and {} after, so `absorb` removed nothing and the loop would not \
                 terminate. The first unconnected node belongs to monument {}",
                unconnected.len(),
                unconnected.first().map(|n| n.monument).unwrap_or_default()
            ));
        }
    }

    let mut lists: Vec<PathList> = Vec::new();
    for (start, _) in segments {
        let mut points: Vec<Vec3> = Vec::new();
        let mut walk = Some(start);
        while let Some(node) = walk {
            let point = finder.nodes[node].point;
            let norm_x = (point.x as f32 + 0.5) / res as f32;
            let norm_z = (point.y as f32 + 0.5) / res as f32;
            let height = height01(&sampler, norm_x, norm_z);
            points.push(sample::denormalize(ctx.terrain, v3(norm_x, height, norm_z)));
            walk = finder.nodes[node].next;
        }
        if points.len() >= MIN_NODES {
            lists.push(powerline(lists.len(), points));
        }
    }

    for list in &mut lists {
        list.path.recalculate_tangents();
    }
    Ok(StageOut { paths: vec![("Powerline", lists)], ..Default::default() })
}

/// Moves every connect point of one monument out of the unconnected set and into the network,
/// whether or not it is the one the route actually reached: a monument is connected as a whole.
fn absorb(unconnected: &mut Vec<PathNode>, network: &mut Vec<PathNode>, monument: usize) {
    network.extend(unconnected.iter().filter(|n| n.monument == monument).cloned());
    unconnected.retain(|n| n.monument != monument);
}

/// The seed set the search starts from before any power line exists: every eighth node of every
/// `Hierarchy == 0` road's procgen chain, in road order.
///
/// `Hierarchy` is the one field the per-order manifest does not carry, so it comes from the run's
/// world-level `paths.json`. The name is unique and a path's hierarchy is fixed at creation, so the
/// two are the same reading.
fn main_road_points(ctx: &StageCtx) -> Result<Vec<Point>, String> {
    let boundary = if ctx.input_dir.join("paths.json").is_file() {
        dump::read(ctx.input_dir, "Road")?
    } else {
        Vec::new()
    };
    // Keyed on the BOUNDARY, not on the trace's run-level paths.json: a generate run's schedule
    // trace has one, and reading its absent boundary seeded the search with nothing.
    if boundary.is_empty() {
        // Both halves from this run: `PathList` carries `hierarchy`, and the chains are the cells
        // the port's own PathFinder built each road from.
        let mut out = Vec::new();
        for list in ctx.paths_of("Road")?.iter().filter(|list| list.hierarchy == 0) {
            let Some(nodes) = ctx.procgen_of(&list.name) else { continue };
            out.extend(every_eighth(&nodes));
        }
        return Ok(out);
    }
    let hierarchy = road_hierarchies(&ctx.trace.join("paths.json"))?;
    let mut out = Vec::new();
    for entry in boundary {
        if hierarchy.get(&entry.name) != Some(&0) {
            continue;
        }
        let nodes = match &entry.procgen {
            Procgen::Nodes(nodes) => nodes,
            // `ProcgenStartNode == null` — the game skips the road outright.
            Procgen::Absent => continue,
            Procgen::Unrecorded => {
                return Err(format!(
                    "{} was captured before PathDump recorded procgenNodes: the seed set for {} \
                     cannot be read, and an empty one is a wrong answer rather than a missing one",
                    ctx.input_dir.display(),
                    entry.name
                ))
            }
        };
        out.extend(every_eighth(nodes));
    }
    Ok(out)
}

/// `if (num % 8 == 0)` with `num` counting from 1 — the 8th, 16th, ... node of the chain.
fn every_eighth(nodes: &[[i32; 2]]) -> impl Iterator<Item = Point> + '_ {
    nodes.iter().skip(7).step_by(8).map(|cell| Point { x: cell[0], y: cell[1] })
}

/// `PathList.Hierarchy` by path name, from the run's world-level `paths.json`.
fn road_hierarchies(path: &Path) -> Result<BTreeMap<String, i64>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let root = json::parse(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut out = BTreeMap::new();
    for entry in root.array() {
        let (Some(name), Some(hierarchy)) = (
            entry.get("name").and_then(Value::string),
            entry.get("hierarchy").and_then(Value::i64),
        ) else {
            continue;
        };
        out.insert(name.to_string(), hierarchy);
    }
    if out.is_empty() {
        return Err(format!("{} carries no path hierarchies", path.display()));
    }
    Ok(out)
}

fn powerline(number: usize, points: Vec<Vec3>) -> PathList {
    PathList {
        name: format!("Powerline {number}"),
        path: PathInterpolator::new(points),
        spline: false,
        start: true,
        end: true,
        width: 0.0,
        inner_padding: 0.0,
        outer_padding: 0.0,
        inner_fade: 0.0,
        outer_fade: 0.0,
        random_scale: 0.0,
        mesh_offset: 0.0,
        terrain_offset: 0.0,
        splat: 0,
        topology: 0,
        // GeneratePowerlineLayout names no Hierarchy, so it keeps C#'s default.
        hierarchy: 0,
    }
}

/// `GeneratePowerlineLayout.PathNode` — bookkeeping, not a search node; see
/// research/2026-10-01-cleanup/pathfinders.md.
#[derive(Clone)]
struct PathNode {
    monument: usize,
    node: usize,
}

/// Regenerates `GenerateRoadRing`'s `PathFinder.Node` chain by re-running the ported stage.
///
/// The stage itself no longer needs this — it reads the chain from the dump's `procgenNodes` — but
/// it is kept as the **independent oracle for that dump**. `road::layout`'s cross-check asserts the
/// two agree cell for cell. Delete this and a wrong or stale
/// `procgenNodes` becomes unfalsifiable, because every consumer would be reading the same source.
#[cfg(test)]
pub(crate) mod road_ring;

#[cfg(test)]
mod tests;
