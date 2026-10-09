//! The ring driver `GenerateRailRing` and `GenerateRoadRing` share verbatim.
//!
//! The two classes are the same code twice over: only the costmap, the walkability test (rails
//! demand all eight neighbours be walkable, roads only the cell itself) and the `PathList`
//! parameters differ. Everything below — the seed corners, the repair loop, the two junction
//! passes and the closing node — is identical in both.
//!
//! Nothing here is seeded. The ring's four (or eight, at size 5000 and up) corners are fixed at
//! `res/4` and `3*res/4`, and the only search is over the costmap; the stage's `seedIn` reaches
//! the road ring solely through `CreateRoadCostmap`'s per-cell jitter, and reaches the rail ring
//! not at all.

use crate::stagekit::pathfinder::{point, Index, PathFinder, Point};
use crate::unity::{v2, Vec2};

pub(crate) const MAX_DEPTH: i32 = 250_000;

struct RingNode {
    attempts: i32,
    position: Point,
    direction: Point,
    next: usize,
    prev: usize,
    path: Option<Index>,
}

fn node(pos_x: i32, pos_y: i32, dir_x: i32, dir_y: i32, stepcount: i32) -> RingNode {
    RingNode {
        attempts: stepcount,
        position: point(pos_x, pos_y),
        direction: point(dir_x, dir_y),
        next: 0,
        prev: 0,
        path: None,
    }
}

/// The ring as a node chain, or `None` on any of the three early returns — a corner that never
/// finds walkable ground, or a repair that runs out of attempts. All three mean "no ring at all".
pub(crate) fn build(
    finder: &mut PathFinder,
    size: u32,
    walkable: fn(&PathFinder, Point) -> bool,
) -> Option<Vec<Point>> {
    let length = finder.resolution();
    let quarter = length / 4;
    let step = 1;
    let stepcount = quarter / step;
    let half = length / 2;
    let (lo, hi) = (quarter, length - quarter);

    let mut list: Vec<RingNode> = if size >= 5000 {
        vec![
            node(half, hi, 0, -step, stepcount),
            node(hi, hi, -step, -step, stepcount),
            node(hi, half, -step, 0, stepcount),
            node(hi, lo, -step, step, stepcount),
            node(half, lo, 0, step, stepcount),
            node(lo, lo, step, step, stepcount),
            node(lo, half, step, 0, stepcount),
            node(lo, hi, step, -step, stepcount),
        ]
    } else {
        vec![
            node(hi, hi, -step, -step, stepcount),
            node(hi, lo, -step, step, stepcount),
            node(lo, lo, step, step, stepcount),
            node(lo, hi, step, -step, stepcount),
        ]
    };
    let count = list.len();

    for j in 0..count {
        list[j].next = (j + 1) % count;
        list[j].prev = (j + count - 1) % count;
        while !walkable(finder, list[j].position) {
            if list[j].attempts <= 0 {
                return None;
            }
            list[j].position = list[j].position + list[j].direction;
            list[j].attempts -= 1;
        }
    }

    for j in 0..count {
        let end = list[list[j].next].position;
        list[j].path = finder.find_path(list[j].position, end, MAX_DEPTH);
    }

    // Repair: whichever unrouted corner sits furthest from the ring's centroid gets nudged along
    // its diagonal and re-routed, biased 1.5x if its predecessor is unrouted too.
    let mut done = false;
    while !done {
        done = true;
        let mut centre = point(0, 0);
        for item in &list {
            centre = centre + item.position;
        }
        centre = centre / count as i32;

        let mut best = f32::MIN;
        let mut chosen: Option<usize> = None;
        for k in 0..count {
            if list[k].path.is_some() {
                continue;
            }
            let offset: Vec2 =
                v2((list[k].position.x - centre.x) as f32, (list[k].position.y - centre.y) as f32);
            let mut distance = offset.magnitude();
            if list[list[k].prev].path.is_none() {
                distance = (distance as f64 * 1.5) as f32;
            }
            if distance > best {
                best = distance;
                chosen = Some(k);
            }
        }
        let Some(k) = chosen else { continue };

        // A do-while: the corner always moves at least once, even if it is already walkable.
        loop {
            if list[k].attempts <= 0 {
                return None;
            }
            list[k].position = list[k].position + list[k].direction;
            list[k].attempts -= 1;
            if walkable(finder, list[k].position) {
                break;
            }
        }
        let end = list[list[k].next].position;
        list[k].path = finder.find_path(list[k].position, end, MAX_DEPTH);
        let previous = list[k].prev;
        let (from, to) = (list[previous].position, list[k].position);
        list[previous].path = finder.find_path(from, to, MAX_DEPTH);
        done = false;
    }

    // Two junction passes, coarse then fine: splice each arc into its successor at the pair of
    // nodes that come within 15 cells, then again at the pair within 1. The first pass rewrites
    // `next` links the second pass walks, so the order matters.
    join(finder, &mut list, 15, true);
    join(finder, &mut list, 1, false);

    // The repair loop only exits once every arc is routed, and a join only ever installs a node.
    let mut head: Option<Index> = None;
    let mut tail: Index = 0;
    for item in &list {
        let path = item.path.expect("every ring arc is routed");
        if head.is_none() {
            head = Some(path);
            tail = path;
        } else {
            finder.nodes[tail].next = Some(path);
        }
        while let Some(next) = finder.nodes[tail].next {
            tail = next;
        }
    }
    let head = head.expect("a ring has at least four corners");

    // Closes the loop with a copy of the first node, which is what makes the interpolator circular.
    let first = finder.nodes[head];
    finder.nodes.push(crate::stagekit::pathfinder::Node { next: None, ..first });
    let closing = finder.nodes.len() - 1;
    finder.nodes[tail].next = Some(closing);

    Some(finder.chain_points(head))
}

/// One junction pass. `reroute` is the 15-cell pass, which bridges the gap with a fresh search;
/// the 1-cell pass just truncates, because the two nodes are already adjacent.
fn join(finder: &mut PathFinder, list: &mut [RingNode], reach: i32, reroute: bool) {
    let count = list.len();
    for j in 0..count {
        let (a, b) = (j, (j + 1) % count);
        let mut last: Option<Index> = None;
        let mut first: Option<Index> = None;
        let mut left = list[a].path;
        while let Some(l) = left {
            let mut right = list[b].path;
            while let Some(r) = right {
                let lp = finder.nodes[l].point;
                let rp = finder.nodes[r].point;
                if (lp.x - rp.x).abs() <= reach && (lp.y - rp.y).abs() <= reach {
                    if last.is_none_or(|at| finder.nodes[l].cost > finder.nodes[at].cost) {
                        last = Some(l);
                    }
                    if first.is_none_or(|at| finder.nodes[r].cost < finder.nodes[at].cost) {
                        first = Some(r);
                    }
                }
                right = finder.nodes[r].next;
            }
            left = finder.nodes[l].next;
        }
        let (Some(last), Some(first)) = (last, first) else { continue };
        if reroute {
            let (from, to) = (finder.nodes[last].point, finder.nodes[first].point);
            if let Some(bridge) = finder.find_path(from, to, MAX_DEPTH) {
                if let Some(after) = finder.nodes[bridge].next {
                    finder.nodes[last].next = Some(after);
                    list[b].path = Some(first);
                }
            }
        } else {
            finder.nodes[last].next = None;
            list[b].path = Some(first);
        }
    }
}
