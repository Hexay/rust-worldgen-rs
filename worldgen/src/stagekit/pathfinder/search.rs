use super::{Index, PathFinder, Point};
use crate::stagekit::pathfinder::frontier::Frontier;

impl PathFinder {
    /// `FindPathReversed(List<Point>, List<Point>, int)`. Returns the head of the node chain, whose
    /// `next` links run to a point in `end`. The single-point overload is this with one-element
    /// lists: `Heuristic(a, [b])` is `Heuristic(a, b)`.
    fn find_path_reversed(
        &mut self,
        start: &[Point],
        end: &[Point],
        mut depth: i32,
    ) -> Option<Index> {
        self.clear_visited();
        let (min_x, max_x, min_y, max_y) = (0, self.res - 1, 0, self.res - 1);

        let mut head = Frontier::default();
        for &from in start {
            let cost = self.cost(from);
            if cost != i32::MAX {
                let heuristic = self.heuristic_list(from, end);
                let node = self.push(from, cost, heuristic, None);
                self.heap_add(&mut head, node);
            }
            self.set_visited(from, cost);
        }

        while !head.is_empty() && {
            let more = depth > 0;
            depth -= 1;
            more
        } {
            let node = head.pop().expect("checked non-empty");
            if self.nodes[node].heuristic == 0 {
                return Some(node);
            }
            for &step in self.neighbours() {
                let next = self.nodes[node].point + step;
                if next.x < min_x || next.x > max_x || next.y < min_y || next.y > max_y {
                    continue;
                }
                let cost = self.cost_from(next, node);
                if cost != i32::MAX {
                    let seen = self.visited_at(next);
                    if seen == 0 || cost < seen {
                        let total = self.nodes[node].cost.wrapping_add(cost);
                        let heuristic = self.heuristic_list(next, end);
                        let child = self.push(next, total, heuristic, Some(node));
                        self.heap_add(&mut head, child);
                        self.set_visited(next, cost);
                    }
                } else {
                    self.set_visited(next, -1);
                }
            }
        }
        None
    }

    /// `FindPath(start, end)` — `FindPathReversed(end, start)`: seeding the search at the
    /// destination is what makes the returned chain run start -> end.
    pub(crate) fn find_path(&mut self, start: Point, end: Point, depth: i32) -> Option<Index> {
        self.find_path_reversed(&[end], &[start], depth)
    }

    /// `FindPathDirected` — unlike the undirected form it never swaps the lists, so the search
    /// always runs from `end` back to `start` and the returned head sits on a `start` point.
    pub(crate) fn find_path_directed(&mut self, start: &[Point], end: &[Point], depth: i32) -> Option<Index> {
        if start.is_empty() || end.is_empty() {
            return None;
        }
        self.find_path_reversed(end, start, depth)
    }

    pub(crate) fn find_path_undirected(
        &mut self,
        start: &[Point],
        end: &[Point],
        depth: i32,
    ) -> Option<Index> {
        if start.is_empty() || end.is_empty() {
            return None;
        }
        if start.len() > end.len() {
            self.find_path_reversed(end, start, depth)
        } else {
            self.find_path_reversed(start, end, depth)
        }
    }

    /// `IsWalkable` — the raw costmap only. `BlockedPointsAdditional` and the push penalty do not
    /// enter into it, so a cell this calls walkable can still cost `int.MaxValue` to enter.
    pub(crate) fn is_walkable(&self, a: Point) -> bool {
        self.at(a) != i32::MAX
    }

    /// `IsWalkableWithNeighbours`. Indexes the neighbours without a bounds check, exactly as the
    /// game does — off the map is an exception there and a panic (or a wrapped row) here.
    pub(crate) fn is_walkable_with_neighbours(&self, a: Point) -> bool {
        self.is_walkable(a) && self.neighbours().iter().all(|&n| self.is_walkable(a + n))
    }

    /// `FindClosestWalkable`. Every step costs 1, so this is a breadth-first spill from `start`
    /// that stops on the first walkable cell.
    pub(crate) fn find_closest_walkable(&mut self, start: Point, mut depth: i32) -> Option<Index> {
        self.clear_visited();
        let (min_x, max_x, min_y, max_y) = (0, self.res - 1, 0, self.res - 1);
        if start.x < min_x || start.x > max_x || start.y < min_y || start.y > max_y {
            return None;
        }

        let heuristic = self.heuristic_walkable(start);
        let first = self.push(start, 1, heuristic, None);
        let mut head = Frontier::default();
        self.heap_add(&mut head, first);
        self.set_visited(start, 1);

        while !head.is_empty() && {
            let more = depth > 0;
            depth -= 1;
            more
        } {
            let node = head.pop().expect("checked non-empty");
            if self.nodes[node].heuristic == 0 {
                return Some(node);
            }
            for &step in self.neighbours() {
                let next = self.nodes[node].point + step;
                if next.x >= min_x && next.x <= max_x && next.y >= min_y && next.y <= max_y
                    && self.visited_at(next) == 0
                {
                    let total = self.nodes[node].cost.wrapping_add(1);
                    let heuristic = self.heuristic_walkable(next);
                    let child = self.push(next, total, heuristic, Some(node));
                    self.heap_add(&mut head, child);
                    self.set_visited(next, 1);
                }
            }
        }
        None
    }

    /// `Reverse` — flips the `next` chain in place and returns its new head.
    pub(crate) fn reverse(&mut self, start: Index) -> Index {
        let mut node: Option<Index> = None;
        let mut next: Option<Index> = None;
        let mut cursor = Some(start);
        while let Some(current) = cursor {
            if let Some(previous) = node {
                self.nodes[previous].next = next;
            }
            next = node;
            node = Some(current);
            cursor = self.nodes[current].next;
        }
        let head = node.expect("reverse of an empty chain");
        self.nodes[head].next = next;
        head
    }

    pub(crate) fn find_end(&self, start: Index) -> Index {
        let mut cursor = start;
        while let Some(next) = self.nodes[cursor].next {
            cursor = next;
        }
        cursor
    }
}
