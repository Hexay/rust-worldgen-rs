//! Phase 3 — join the station stubs into a network, and phase 4a — mark what the paths crossed.
//!
//! ```csharp
//! while (unconnectedNodeList.Count != 0 || secondaryNodeList.Count != 0)
//! {
//!     if (unconnectedNodeList.Count == 0) { /* promote one monument's worth, arm the push */ }
//!     list7 = unconnected.points;
//!     list6 = connected.points ++ secondary.points ++ list5;
//!     node2 = pathFinder.FindPathUndirected(list6, list7, 100000);
//!     ...
//! }
//! ```
//!
//! The three lists are ordered and the order is observable: `list6` seeds `FindPathReversed`, whose
//! frontier breaks equal-order ties by insertion, and `[0]` / `.Find` are read directly. They are
//! therefore kept as index lists over the node arena rather than as a per-node tag.
//!
//! `PushMultiplier` is armed only on the promotion branch and is **never disarmed** — once a monument
//! has been promoted, every later search in this stage pays the push cost around that monument's
//! cell. That is in the C#: the three fields are set inside the `if` and nothing clears them.

use crate::stagekit::pathfinder::{point, Point};

use super::lattice::Lattice;
use super::MAX_DEPTH;

/// Phase 3. Runs to completion — the loop always terminates because every iteration either moves a
/// node out of both working lists or fails a search and retires one.
pub(crate) fn connect_all(lattice: &mut Lattice) {
    while !lattice.unconnected.is_empty() || !lattice.secondary.is_empty() {
        if lattice.unconnected.is_empty() {
            promote(lattice);
        }

        let end: Vec<Point> = lattice.unconnected.iter().map(|&n| lattice.nodes[n].point).collect();
        let mut start: Vec<Point> =
            lattice.connected.iter().map(|&n| lattice.nodes[n].point).collect();
        start.extend(lattice.secondary.iter().map(|&n| lattice.nodes[n].point));
        start.extend(lattice.visited.iter().copied());

        let Some(head) = lattice.finder.find_path_undirected(&start, &end, MAX_DEPTH) else {
            // No route: the whole monument goes back to `secondary`, and the node that led the
            // attempt is retired to `connected` regardless.
            let leader = lattice.unconnected[0];
            retire(lattice, leader);
            continue;
        };

        let tail = lattice.finder.find_end(head);
        lattice.segments.push((head, tail));
        let (from, to) = (lattice.finder.nodes[head].point, lattice.finder.nodes[tail].point);

        // `.Find` on a list the C# never checks for null — an unmatched endpoint would throw there,
        // so it is an invariant, not a case to fall through.
        let Some(&leader) =
            lattice.unconnected.iter().find(|&&n| touches(lattice, n, from, to))
        else {
            panic!("the path found does not end on any unconnected node")
        };
        retire(lattice, leader);

        if let Some(&also) = lattice.secondary.iter().find(|&&n| touches(lattice, n, from, to)) {
            lattice.secondary.retain(|&n| n != also);
            lattice.connected.push(also);
        }

        // Every interior node of the chain becomes a future start point. The two endpoints are
        // excluded: `node6 != node2 && node6.next != null`.
        let chain = lattice.finder.chain(head);
        for &node in chain.iter().skip(1).take(chain.len().saturating_sub(2)) {
            lattice.visited.push(lattice.finder.nodes[node].point);
        }
    }
}

fn touches(lattice: &Lattice, node: usize, from: Point, to: Point) -> bool {
    let at = lattice.nodes[node].point;
    at == from || at == to
}

/// `secondaryNodeList.AddRange(unconnected.Where(same monument)); unconnected.RemoveAll(same
/// monument); secondaryNodeList.Remove(leader); list4.Add(leader);`
///
/// The leader is added to `secondary` by the `AddRange` and removed again on the next line, so its
/// net destination is `connected` — but the *other* nodes of its monument really do move, and they
/// arrive at the end of `secondary` in `unconnected` order.
fn retire(lattice: &mut Lattice, leader: usize) {
    let monument = lattice.nodes[leader].monument;
    let moved: Vec<usize> =
        lattice.unconnected.iter().copied().filter(|&n| lattice.nodes[n].monument == monument).collect();
    lattice.secondary.extend(moved);
    lattice.unconnected.retain(|&n| lattice.nodes[n].monument != monument);
    lattice.secondary.retain(|&n| n != leader);
    lattice.connected.push(leader);
}

/// The `unconnectedNodeList.Count == 0` branch: promote one monument's nodes out of `secondary` and
/// aim the pathfinder's push field at that monument's cell.
fn promote(lattice: &mut Lattice) {
    let head = lattice.secondary[0];
    let monument = lattice.nodes[head].monument;
    let moved: Vec<usize> =
        lattice.secondary.iter().copied().filter(|&n| lattice.nodes[n].monument == monument).collect();
    lattice.unconnected.extend(moved);
    lattice.secondary.retain(|&n| lattice.nodes[n].monument != monument);

    // `FindClosest` returns null when the monument list is empty, and the C# would throw here. A
    // node with no monument means `landmarks.json` had none, which is a broken input rather than a
    // case to invent behaviour for.
    let at = monument.expect("a path node without a monument — landmarks.json listed none");
    let (x, y) = lattice.grid.world_to_grid(lattice.monuments[at]);
    lattice.finder.push_point = point(x, y);
    lattice.finder.push_radius = 2;
    lattice.finder.push_distance = 2;
    lattice.finder.push_multiplier = 16;
}

/// Phase 4a — every step of every accepted path marks both of its cells.
pub(crate) fn hash_segments(lattice: &mut Lattice) {
    for (head, _) in lattice.segments.clone() {
        let chain = lattice.finder.chain(head);
        for pair in chain.windows(2) {
            let (a, b) = (lattice.finder.nodes[pair[0]].point, lattice.finder.nodes[pair[1]].point);
            lattice.connect(a, b);
        }
    }
}
