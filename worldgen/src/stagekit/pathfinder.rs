//! `PathFinder` and the `IntrusiveMinHeap` it pops from, transcribed from Facepunch's IL. The one
//! copy every A* caller in the port uses: road, rail and powerline layout, the rail/road rings,
//! rail branching, the dungeon grid and the boat path.
//!
//! The heap's quirks decide which of several equal-cost routes wins, so its pop order is reproduced
//! exactly — see [`frontier`]. `visited` holds the step cost, not the accumulated cost, and
//! is re-entered whenever a cheaper *step* reaches the cell, so a cell is expanded many times.
//!
//! Nodes form a tree (each carries `next`, the step toward the goal) and `Reverse` and the ring
//! stages rewrite those links, so they live in an arena and are addressed by index. The arena is
//! never cleared by a search: chains returned by earlier searches stay valid.

use std::collections::HashSet;

use frontier::Frontier;

pub(crate) mod frontier;

mod cost;
mod search;
#[cfg(test)]
mod tests;

pub(crate) type Index = usize;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Hash)]
pub(crate) struct Point {
    pub(crate) x: i32,
    pub(crate) y: i32,
}

pub(crate) fn point(x: i32, y: i32) -> Point {
    Point { x, y }
}

impl std::ops::Add for Point {
    type Output = Point;
    fn add(self, rhs: Point) -> Point {
        point(self.x + rhs.x, self.y + rhs.y)
    }
}

impl std::ops::Div<i32> for Point {
    type Output = Point;
    fn div(self, rhs: i32) -> Point {
        point(self.x / rhs, self.y / rhs)
    }
}

/// `PathFinder.GetPoint` and `MonumentInfo.GetPathFinderPoint`, which are the same three lines:
/// truncate then clamp, scaled by `res` rather than `res - 1`. The product is truncated wide, never
/// stored: at 4500, x = -1260 normalises to 0.21999999 and `* 600` is 131.9999993, not f32's 132.
pub(crate) fn grid_point(sampler: &crate::terrain::sample::Sampler, world: crate::unity::Vec3, res: i32) -> Point {
    let cell = |norm: f32| crate::unity::clamp_int((norm as f64 * res as f64) as i32, 0, res - 1);
    point(cell(sampler.normalize_x(world.x)), cell(sampler.normalize_z(world.z)))
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Node {
    pub(crate) point: Point,
    pub(crate) cost: i32,
    pub(crate) heuristic: i32,
    /// The parent while the search runs; the successor once a path is returned.
    pub(crate) next: Option<Index>,
}

/// The eight Moore neighbours in the game's declaration order — the order decides which of two
/// equal-cost neighbours is queued first, and the heap keeps insertion order within a tie.
const MOORE: [Point; 8] = [
    Point { x: 0, y: 1 },
    Point { x: -1, y: 0 },
    Point { x: 1, y: 0 },
    Point { x: 0, y: -1 },
    Point { x: -1, y: 1 },
    Point { x: 1, y: 1 },
    Point { x: -1, y: -1 },
    Point { x: 1, y: -1 },
];

pub(crate) struct PathFinder {
    /// `int[res, res]`, C# row-major, indexed `[point.x, point.y]`.
    costmap: Vec<i32>,
    res: i32,
    diagonals: bool,
    directional: bool,
    visited: Vec<i32>,
    pub(crate) nodes: Vec<Node>,
    pub(crate) push_point: Point,
    pub(crate) push_radius: i32,
    pub(crate) push_distance: i32,
    pub(crate) push_multiplier: i32,
    pub(crate) push_points_additional: Vec<Point>,
    pub(crate) blocked_points_additional: HashSet<Point>,
}

impl PathFinder {
    /// `new PathFinder(costmap, diagonals: true, directional: true)` — the defaults, and what every
    /// caller but `GenerateDungeonGrid` constructs.
    pub(crate) fn new(costmap: Vec<i32>, res: i32) -> Self {
        PathFinder::with_diagonals(costmap, res, true)
    }

    /// `new PathFinder(costmap, diagonals)`. `GenerateDungeonGrid` is the one caller that passes
    /// `false`, and the flag moves **two** things at once — the neighbour set ([`Self::neighbours`])
    /// and the heuristic ([`Self::heuristic`]). Spelling one without the other yields paths that
    /// look plausible and are not the game's: a Manhattan heuristic over an 8-neighbour set is
    /// inadmissible on diagonal steps, and a Chebyshev heuristic over a 4-neighbour set
    /// under-estimates by up to a factor of two. Both misspellings change the pop order silently
    /// rather than erroring.
    pub(crate) fn with_diagonals(costmap: Vec<i32>, res: i32, diagonals: bool) -> Self {
        PathFinder {
            costmap,
            res,
            diagonals,
            directional: true,
            visited: Vec::new(),
            nodes: Vec::new(),
            push_point: Point::default(),
            push_radius: 0,
            push_distance: 0,
            push_multiplier: 0,
            push_points_additional: Vec::new(),
            blocked_points_additional: HashSet::new(),
        }
    }

    /// `neighbors` — the array the constructor picked, expanded in declaration order. The first
    /// four entries of [`MOORE`] are the von Neumann set, which is why one array serves both.
    fn neighbours(&self) -> &'static [Point] {
        if self.diagonals {
            &MOORE
        } else {
            &MOORE[..4]
        }
    }

    /// `GetResolution(int)` — `costmap.GetLength(dimension)`, and the costmap is always square, so
    /// the argument every caller passes (`0`) cannot change the answer.
    pub(crate) fn resolution(&self) -> i32 {
        self.res
    }

    fn at(&self, p: Point) -> i32 {
        self.costmap[(p.x * self.res + p.y) as usize]
    }

    /// `costmap[p.x, p.y] = value`. `GenerateDungeonGrid` writes the lattice back as it places
    /// cells, so a later search routes around what an earlier one committed to.
    pub(crate) fn set_cost(&mut self, p: Point, value: i32) {
        let index = (p.x * self.res + p.y) as usize;
        self.costmap[index] = value;
    }

    fn order(&self, index: Index) -> i32 {
        self.nodes[index].cost.wrapping_add(self.nodes[index].heuristic)
    }

    fn push(&mut self, point: Point, cost: i32, heuristic: i32, next: Option<Index>) -> Index {
        self.nodes.push(Node { point, cost, heuristic, next });
        self.nodes.len() - 1
    }

    fn heap_add(&self, head: &mut Frontier, item: Index) {
        head.add(item, self.order(item));
    }

    fn clear_visited(&mut self) {
        let cells = (self.res * self.res) as usize;
        if self.visited.len() != cells {
            self.visited = vec![0; cells];
        } else {
            self.visited.iter_mut().for_each(|v| *v = 0);
        }
    }

    fn visited_at(&self, p: Point) -> i32 {
        self.visited[(p.x * self.res + p.y) as usize]
    }

    fn set_visited(&mut self, p: Point, value: i32) {
        self.visited[(p.x * self.res + p.y) as usize] = value;
    }

    /// The chain from `head` to its end, in `next` order.
    pub(crate) fn chain(&self, head: Index) -> Vec<Index> {
        let mut chain = Vec::new();
        let mut cursor = Some(head);
        while let Some(node) = cursor {
            chain.push(node);
            cursor = self.nodes[node].next;
        }
        chain
    }

    /// The cells of the chain from `head`, in `next` order.
    pub(crate) fn chain_points(&self, head: Index) -> Vec<Point> {
        self.chain(head).into_iter().map(|node| self.nodes[node].point).collect()
    }
}
