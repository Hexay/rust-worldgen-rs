//! Re-running `GenerateRoadRing` to recover the ring road's `PathFinder.Node` chain.
//!
//! `GeneratePowerlineLayout` seeds its search with every eighth node of every `Hierarchy == 0`
//! road, reached through `PathList.ProcgenStartNode`. That is a linked list of cost-grid cells, not
//! geometry, and no snapshot holds it: `paths.bin` records the road after `Smoothen` and
//! `Resample`, which cannot be inverted back to cells. The same problem `GenerateErosionSplat` has
//! with the erosion delta, and the same answer — re-run the producing stage from *its* boundary,
//! which is what `StageCtx.trace` is for.
//!
//! Below size 4000 this is not called: `GenerateRoadRing` has `MinWorldSize = 4000`, so no road has
//! `Hierarchy == 0` and the seed set is genuinely empty.

use std::path::Path;

use super::{costmap_terrain, sampler_pair};
use crate::stagekit::pathfinder::{Node, PathFinder, Point};
use crate::terrain::context::Context;
use crate::formats::json::{self, Value};
use crate::terrain::sample::Sampler;
use crate::math::seed;
use crate::terrain::Terrain;
use crate::unity::{v3, UP};

const MAX_DEPTH: i32 = 250_000;

/// `TerrainPath.CreateRoadCostmap(ref seed, trail: false)`.
///
/// Unlike the powerline map this one *does* draw: one `SeedRandom.Range(100, 200)` per cell, in
/// z-major order, so the whole grid is one chained stream off the stage's `seedIn`.
fn road_costmap(sampler: &Sampler, normals: &Sampler, res: i32, seed_state: &mut u32) -> Vec<i32> {
    const IMPASSABLE: i32 = 196_996;
    const IMPASSABLE_WIDE: i32 = 10_487_296;
    const BLOCKED: i32 = 2;
    const EXPENSIVE: i32 = 49_152;

    let mut map = vec![0i32; (res * res) as usize];
    for z in 0..res {
        let norm_z = (z as f32 + 0.5) / res as f32;
        for x in 0..res {
            let norm_x = (x as f32 + 0.5) / res as f32;
            let jitter = seed::range_i32(seed_state, 100, 200);
            let slope = UP.angle(normals.get_normal(v3(norm_x, 0.0, norm_z)));
            let near = sampler.get_topology_radius_norm(norm_x, norm_z, 5.0);
            let far = sampler.get_topology_radius_norm(norm_x, norm_z, 15.0);
            let at = (x * res + z) as usize;
            map[at] = if slope > 20.0 || near & IMPASSABLE != 0 || far & IMPASSABLE_WIDE != 0 {
                i32::MAX
            } else if near & EXPENSIVE != 0 {
                5000
            } else if near & BLOCKED != 0 || sampler.get_blocked_radius_norm(norm_x, norm_z, 5.0) {
                5000
            } else {
                1 + (slope * slope * 10.0) as i32 + jitter
            };
        }
    }
    map
}

struct RingNode {
    attempts: i32,
    position: Point,
    direction: Point,
    path: Option<usize>,
}

/// Every eighth node of the ring road's chain, in chain order — the `list5` the powerline stage
/// starts from. An empty vector means the ring stage bailed, which the game also treats as "no
/// main road".
pub(crate) fn seed_points(trace: &Path, terrain: &Terrain, res: i32) -> Result<Vec<Point>, String> {
    let Some((order, seed_in)) = ring_stage(trace)? else { return Ok(Vec::new()) };
    let snapshots = trace.join("snapshots");
    let name = format!("{order:03}-GenerateRoadRing-in");
    let input_dir = crate::formats::snapshots::snapshot_dir(&snapshots, &name)
        .ok_or_else(|| format!("no {name} snapshot in {}", snapshots.display()))?;
    let input = Context::load(terrain.size, terrain.position.y, &input_dir)?;

    let identity = costmap_terrain(terrain)?;
    let (sampler, normals) = sampler_pair(&input, terrain, &identity);
    let mut state = seed_in;
    let costmap = road_costmap(&sampler, &normals, res, &mut state);
    let mut finder = PathFinder::new(costmap, res);

    let Some(chain) = ring(&mut finder, res) else { return Ok(Vec::new()) };
    Ok(every_eighth(&finder, chain))
}

/// The node chain `GenerateRoadRing` hands to `PathList.ProcgenStartNode`, or `None` where the
/// stage gives up — an unwalkable corner it cannot step off, or a gap it cannot bridge.
pub(super) fn ring(finder: &mut PathFinder, res: i32) -> Option<usize> {
    let quarter = res / 4;
    let mut nodes = corners(res, quarter);

    for node in &mut nodes {
        while finder.cost(node.position) == i32::MAX {
            if node.attempts <= 0 {
                return None;
            }
            node.position = step(node.position, node.direction);
            node.attempts -= 1;
        }
    }

    let count = nodes.len();
    for index in 0..count {
        let (from, to) = (nodes[index].position, nodes[(index + 1) % count].position);
        nodes[index].path = finder.find_path(from, to, MAX_DEPTH);
    }

    // Any corner that could not reach its successor is walked inward and re-routed, the furthest
    // from the ring's centroid first, until every arc exists.
    loop {
        let mut centre = Point { x: 0, y: 0 };
        for node in &nodes {
            centre = Point { x: centre.x + node.position.x, y: centre.y + node.position.y };
        }
        centre = Point { x: centre.x / count as i32, y: centre.y / count as i32 };

        let mut worst = f32::MIN;
        let mut chosen: Option<usize> = None;
        for index in 0..count {
            if nodes[index].path.is_some() {
                continue;
            }
            let (dx, dy) =
                ((nodes[index].position.x - centre.x) as f32, (nodes[index].position.y - centre.y) as f32);
            let mut distance = (dx * dx + dy * dy).sqrt();
            let previous = (index + count - 1) % count;
            if nodes[previous].path.is_none() {
                distance *= 1.5;
            }
            if distance > worst {
                worst = distance;
                chosen = Some(index);
            }
        }
        let Some(index) = chosen else { break };

        loop {
            if nodes[index].attempts <= 0 {
                return None;
            }
            nodes[index].position = step(nodes[index].position, nodes[index].direction);
            nodes[index].attempts -= 1;
            if finder.cost(nodes[index].position) != i32::MAX {
                break;
            }
        }
        let next = (index + 1) % count;
        let previous = (index + count - 1) % count;
        nodes[index].path = finder.find_path(nodes[index].position, nodes[next].position, MAX_DEPTH);
        nodes[previous].path =
            finder.find_path(nodes[previous].position, nodes[index].position, MAX_DEPTH);
    }

    // Two passes of the same join, coarse then exact: bridge the two arcs where they come within
    // 15 cells, then trim wherever they already touch.
    join(finder, &mut nodes, 15, true);
    join(finder, &mut nodes, 1, false);

    let mut head: Option<usize> = None;
    let mut tail: Option<usize> = None;
    for node in &nodes {
        let path = node.path?;
        match head {
            None => {
                head = Some(path);
                tail = Some(path);
            }
            Some(_) => finder.nodes[tail?].next = Some(path),
        }
        let mut at = tail?;
        while let Some(next) = finder.nodes[at].next {
            at = next;
        }
        tail = Some(at);
    }

    let head = head?;
    let closing = finder.nodes[head];
    finder.nodes.push(Node { next: None, ..closing });
    let closing = finder.nodes.len() - 1;
    finder.nodes[tail?].next = Some(closing);
    Some(head)
}

/// `RingNode` starts for a world under 5000: the four corners of the middle half of the map, each
/// aimed at the centre.
fn corners(res: i32, quarter: i32) -> Vec<RingNode> {
    let (low, high) = (quarter, res - quarter);
    let make = |x: i32, y: i32, dx: i32, dy: i32| RingNode {
        attempts: quarter,
        position: Point { x, y },
        direction: Point { x: dx, y: dy },
        path: None,
    };
    vec![
        make(high, high, -1, -1),
        make(high, low, -1, 1),
        make(low, low, 1, 1),
        make(low, high, 1, -1),
    ]
}

fn step(point: Point, direction: Point) -> Point {
    Point { x: point.x + direction.x, y: point.y + direction.y }
}

/// Where consecutive arcs pass within `reach` cells, the first arc is cut at its most expensive
/// such node and the second restarted at its cheapest. With `bridge`, an A* run fills the gap
/// between them; without, the cut is simply made.
fn join(finder: &mut PathFinder, nodes: &mut [RingNode], reach: i32, bridge: bool) {
    let count = nodes.len();
    for index in 0..count {
        let next = (index + 1) % count;
        let (Some(first), Some(second)) = (nodes[index].path, nodes[next].path) else { continue };

        let mut cut: Option<usize> = None;
        let mut resume: Option<usize> = None;
        let mut a = Some(first);
        while let Some(left) = a {
            let mut b = Some(second);
            while let Some(right) = b {
                let dx = (finder.nodes[left].point.x - finder.nodes[right].point.x).abs();
                let dy = (finder.nodes[left].point.y - finder.nodes[right].point.y).abs();
                if dx <= reach && dy <= reach {
                    if cut.is_none_or(|at| finder.nodes[left].cost > finder.nodes[at].cost) {
                        cut = Some(left);
                    }
                    if resume.is_none_or(|at| finder.nodes[right].cost < finder.nodes[at].cost) {
                        resume = Some(right);
                    }
                }
                b = finder.nodes[right].next;
            }
            a = finder.nodes[left].next;
        }

        let (Some(cut), Some(resume)) = (cut, resume) else { continue };
        if !bridge {
            finder.nodes[cut].next = None;
            nodes[next].path = Some(resume);
            continue;
        }
        let (from, to) = (finder.nodes[cut].point, finder.nodes[resume].point);
        if let Some(found) = finder.find_path(from, to, MAX_DEPTH) {
            if let Some(after) = finder.nodes[found].next {
                finder.nodes[cut].next = Some(after);
                nodes[next].path = Some(resume);
            }
        }
    }
}

fn every_eighth(finder: &PathFinder, chain: usize) -> Vec<Point> {
    let mut out = Vec::new();
    let mut count = 1;
    let mut walk = Some(chain);
    while let Some(node) = walk {
        if count % 8 == 0 {
            out.push(finder.nodes[node].point);
        }
        count += 1;
        walk = finder.nodes[node].next;
    }
    out
}

/// `(order, seedIn)` of the `GenerateRoadRing` record, or `None` where the trace has no such stage.
fn ring_stage(trace: &Path) -> Result<Option<(u32, u32)>, String> {
    let path = trace.join("stages.jsonl");
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    for line in text.lines() {
        let Ok(record) = json::parse(line) else { continue };
        // The file interleaves stage records with snapshot and draw records that carry the same
        // `type` but no seed.
        if record.get("kind").and_then(Value::string) != Some("stage") {
            continue;
        }
        let class = record.get("type").and_then(Value::string).unwrap_or_default();
        if class.rsplit('.').next() != Some("GenerateRoadRing") {
            continue;
        }
        let order = record.get("order").and_then(Value::i64).ok_or("stage record has no order")?;
        let seed = record.get("seedIn").and_then(Value::i64).ok_or("stage record has no seedIn")?;
        return Ok(Some((order as u32, seed as u32)));
    }
    Ok(None)
}
