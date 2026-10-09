//! Pins the primitives that are not obvious from the C#: the costmap resolution and the shared
//! PathFinder's heuristic and walkability as the ring uses them. The heap's insertion quirk is
//! pinned in `frontier::tests`.

use super::costmap;
use crate::stagekit::pathfinder::{point, PathFinder};

#[test]
fn costmap_resolution_truncates() {
    assert_eq!(costmap::resolution(4500), 600);
    assert_eq!(costmap::resolution(1000), 133);
    assert_eq!(costmap::resolution(3000), 400);
}

#[test]
fn heuristic_is_chebyshev_with_diagonals() {
    let finder = PathFinder::new(vec![1; 16], 4);
    assert_eq!(finder.heuristic(point(0, 0), point(3, 1)), 3);
    assert_eq!(finder.heuristic(point(2, 2), point(2, 2)), 0);
}

#[test]
fn blocked_cells_cost_max() {
    let mut map = vec![1000; 4];
    map[3] = i32::MAX;
    let finder = PathFinder::new(map, 2);
    assert_eq!(finder.cost(point(1, 1)), i32::MAX);
    assert!(!finder.is_walkable(point(1, 1)));
    assert!(finder.is_walkable(point(0, 0)));
}
