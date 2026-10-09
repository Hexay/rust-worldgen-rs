//! `GenerateRoadLayout` — one class, two scene instances: "Road Layout" (order 69) and "Trail
//! Layout" (order 71). The only field that differs is `RoadType`, which selects both the costmap
//! (trails may not cross the 49152 topology at all, roads pay 5000 for it) and the carving
//! parameters of the paths it produces. There is one implementation, registered with
//! `description: None`, and `fields.RoadType` drives it.
//!
//! Unlike `GenerateRiverLayout` this stage is not a walk over the terrain: it is A* over
//! `TerrainPath.CreateRoadCostmap`, between the `TerrainPathConnect` children of the monuments
//! placed so far, plus every eighth node of the roads that already exist. Those existing chains are
//! `PathFinder.Node` lists held on the live `PathList` objects, and the smoothed-and-resampled
//! nodes in `paths.bin` cannot be inverted back to the integer cells they came from — the probe
//! therefore dumps the chain itself as `procgenNodes`. See [`stage::prior_roads`].
//!
//! Claimed output is the `"Road"` path list and `placement` — each finished path calls
//! `AdjustPlacementMap(20)`, and that is the only map this stage writes.
//!
//! Connector endpoints need the captured placed-connector transforms; see
//! `connects::world_connects`. Traces without that field miss by an ulp.

mod costmap;
mod stage;
#[cfg(test)]
mod tests;

pub(crate) use stage::run;

use crate::stagekit::path::{PathInterpolator, PathList};
use crate::terrain::sample::Sampler;
use crate::unity::{self, v3, Vec3};

use crate::terrain::sample::{denormalize_x, denormalize_z};
use costmap::road_costmap;
use crate::stagekit::monument::connects::path_finder_radius as monument_radius;
use crate::stagekit::pathfinder::grid_point;
use crate::stagekit::monument::connects::Monument;
use crate::stagekit::pathfinder::{Index, PathFinder, Point};

const MAX_DEPTH: i32 = 100000;

/// `GenerateRoadLayout.PathNode` — bookkeeping around a search result, not a search node (see
/// research/2026-10-01-cleanup/pathfinders.md). `id` stands in for C#'s reference identity, which
/// `List.Remove` and `List.Find` both rely on.
#[derive(Clone)]
struct PathNode {
    id: usize,
    monument: usize,
    /// `TerrainPathConnect.transform.position`.
    target: Vec3,
    node: Index,
}

struct Segment {
    start: Index,
    end: Index,
    origin: Option<Vec3>,
    target: Option<Vec3>,
}

fn generate(
    sampler: &Sampler,
    placement: &[bool],
    stage_seed: u32,
    road_type: &str,
    monuments: &[Monument],
    prior_count: usize,
    existing: &[Vec<Point>],
) -> (Vec<PathList>, Vec<(String, Vec<[i32; 2]>)>) {
    let mut chains: Vec<(String, Vec<[i32; 2]>)> = Vec::new();
    let trail = road_type == "Trail";
    let mut seed = stage_seed;
    let res = (sampler.terrain.size as f32 / 7.5) as i32;
    let mut finder = PathFinder::new(road_costmap(sampler, placement, &mut seed, trail, res), res);

    // list6 — every eighth node of every road that already has a procgen chain.
    let mut anchors: Vec<Point> = Vec::new();
    for chain in existing {
        for (offset, node) in chain.iter().enumerate() {
            if (offset + 1) % 8 == 0 {
                anchors.push(*node);
            }
        }
    }

    let mut open: Vec<PathNode> = Vec::new();
    let mut deferred: Vec<PathNode> = Vec::new();
    let mut done: Vec<PathNode> = Vec::new();
    let mut next_id = 0;
    for (index, monument) in monuments.iter().enumerate() {
        if monument.kind == "Roadside" {
            continue;
        }
        for connect in &monument.connects {
            if connect.kind != road_type {
                continue;
            }
            let position = connect.position;
            let cell = grid_point(sampler, position, res);
            if let Some(node) = finder.find_closest_walkable(cell, MAX_DEPTH) {
                open.push(PathNode { id: next_id, monument: index, target: position, node });
                next_id += 1;
            }
        }
    }

    let mut segments: Vec<Segment> = Vec::new();
    while !open.is_empty() || !deferred.is_empty() {
        if open.is_empty() {
            let monument = deferred[0].monument;
            open.extend(deferred.iter().filter(|x| x.monument == monument).cloned());
            deferred.retain(|x| x.monument != monument);
            let radius = monument_radius(&monuments[monument], sampler.terrain, res);
            finder.push_point = grid_point(sampler, monuments[monument].position, res);
            finder.push_radius = radius;
            finder.push_distance = radius;
            finder.push_multiplier = 50000;
        }

        let ends: Vec<Point> = open.iter().map(|x| finder.nodes[x.node].point).collect();
        let mut starts: Vec<Point> = done.iter().map(|x| finder.nodes[x.node].point).collect();
        starts.extend(deferred.iter().map(|x| finder.nodes[x.node].point));
        starts.extend(anchors.iter().copied());

        let Some(head) = finder.find_path_undirected(&starts, &ends, MAX_DEPTH) else {
            // Nothing reachable from this monument: defer its whole group and mark it done.
            let node = open[0].clone();
            open.retain(|x| {
                if x.monument == node.monument {
                    deferred.push(x.clone());
                    false
                } else {
                    true
                }
            });
            remove_first(&mut deferred, node.id);
            done.push(node);
            continue;
        };

        let chain = finder.chain(head);
        segments.push(Segment {
            start: head,
            end: *chain.last().expect("a path chain is never empty"),
            origin: None,
            target: None,
        });
        let (start_point, end_point) = {
            let segment = segments.last().expect("just pushed");
            (finder.nodes[segment.start].point, finder.nodes[segment.end].point)
        };
        let touches = |x: &PathNode| {
            finder.nodes[x.node].point == start_point || finder.nodes[x.node].point == end_point
        };

        let node = open.iter().find(|x| touches(x)).cloned().expect("the path ends on an open node");
        open.retain(|x| {
            if x.monument == node.monument {
                deferred.push(x.clone());
                false
            } else {
                true
            }
        });
        remove_first(&mut deferred, node.id);
        done.push(node);

        if let Some(other) = deferred.iter().find(|x| touches(x)).cloned() {
            remove_first(&mut deferred, other.id);
            done.push(other);
        }

        for (offset, node) in chain.iter().enumerate() {
            if (offset + 1) % 8 == 0 {
                anchors.push(finder.nodes[*node].point);
            }
        }
    }

    // Extend each segment through the monument connect it landed on, so the path reaches the
    // monument rather than the walkable cell nearest it.
    for target in &done {
        let cell = finder.nodes[target.node].point;
        let found = segments
            .iter()
            .position(|s| finder.nodes[s.start].point == cell || finder.nodes[s.end].point == cell);
        let Some(index) = found else { continue };
        if finder.nodes[segments[index].start].point == cell {
            let head = finder.reverse(target.node);
            finder.nodes[target.node].next = Some(segments[index].start);
            segments[index].start = head;
            segments[index].origin = Some(target.target);
        } else if finder.nodes[segments[index].end].point == cell {
            let end = segments[index].end;
            finder.nodes[end].next = Some(target.node);
            segments[index].end = finder.find_end(target.node);
            segments[index].target = Some(target.target);
        }
    }

    let mut roads: Vec<PathList> = Vec::new();
    for segment in &segments {
        let chain = finder.chain(segment.start);
        let mut points: Vec<Vec3> = Vec::with_capacity(chain.len());
        let (mut starts_at_monument, mut ends_at_monument) = (false, false);
        for node in &chain {
            let cell = finder.nodes[*node].point;
            let mut norm_x = (cell.x as f32 + 0.5) / res as f32;
            let mut norm_z = (cell.y as f32 + 0.5) / res as f32;
            if *node == segment.start {
                if let Some(origin) = segment.origin {
                    starts_at_monument = true;
                    norm_x = sampler.normalize_x(origin.x);
                    norm_z = sampler.normalize_z(origin.z);
                }
            } else if *node == segment.end {
                if let Some(target) = segment.target {
                    ends_at_monument = true;
                    norm_x = sampler.normalize_x(target.x);
                    norm_z = sampler.normalize_z(target.z);
                }
            }
            let y = unity::max(sampler.get_height_norm(norm_x, norm_z), 1.0);
            points.push(v3(
                denormalize_x(sampler.terrain, norm_x),
                y,
                denormalize_z(sampler.terrain, norm_z),
            ));
        }
        if points.len() < 2 {
            continue;
        }

        let number = prior_count + roads.len();
        // The cells this route was built from, kept before `create_segment` smooths and resamples
        // the geometry — after that the grid is unrecoverable, which is why a later stage cannot
        // rebuild them and `StageOut::procgen` exists to carry them.
        let cells: Vec<[i32; 2]> = chain
            .iter()
            .map(|node| {
                let cell = finder.nodes[*node].point;
                [cell.x, cell.y]
            })
            .collect();
        let mut path = create_segment(number, points, trail);
        chains.push((path.name.clone(), cells));
        path.start = starts_at_monument;
        path.end = ends_at_monument;
        path.path.smoothen(4, v3(1.0, 0.0, 1.0));
        path.path.smoothen(16, v3(0.0, 1.0, 0.0));
        path.path.resample(7.5);
        path.path.recalculate_tangents();
        roads.push(path);
    }
    (roads, chains)
}

/// `List<T>.Remove(item)` — reference equality, so only the first copy goes.
fn remove_first(list: &mut Vec<PathNode>, id: usize) {
    if let Some(index) = list.iter().position(|x| x.id == id) {
        list.remove(index);
    }
}

fn create_segment(number: usize, points: Vec<Vec3>, trail: bool) -> PathList {
    // Hierarchy rides the same branch as the width: a trail is 2, a road is 1. GenerateRoadLayout
    // sets both literals in the same two arms.
    let (width, inner_padding, splat, hierarchy) =
        if trail { (4.0, 1.0 * 0.4, 1, 2) } else { (10.0, 1.0, 128, 1) };
    PathList {
        name: format!("Road {number}"),
        path: PathInterpolator::new(points),
        spline: true,
        start: false,
        end: false,
        width,
        inner_padding,
        outer_padding: 1.0,
        inner_fade: 1.0,
        outer_fade: 8.0,
        random_scale: 0.75,
        mesh_offset: 0.0,
        terrain_offset: -0.125,
        splat,
        topology: 2048,
        hierarchy,
    }
}
