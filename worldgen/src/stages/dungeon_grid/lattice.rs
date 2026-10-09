//! The three parallel grids the stage keeps over one set of cells, and the node lists phase 3 walks.
//!
//! `WorldSpaceGrid<Prefab<DungeonGridCell>>` is indexed `[y * CellCount + x]`; the `int[,]` cost map
//! and the `DungeonGridConnectionHash[,]` are indexed `[x, y]`. The two orders are **not**
//! interchangeable — `PathFinder` reads the cost map with the second one.
//!
//! The cost map lives *inside* the `PathFinder`, written through
//! [`crate::pathfinder::PathFinder::set_cost`], because the C# hands the finder a reference to an
//! `int[,]` it goes on mutating as stations are placed.

use crate::stagekit::pathfinder::{PathFinder, Point};
use crate::unity::Vec3;
use crate::terrain::worldspacegrid::Grid;

use crate::stagekit::dungeon::grid_dump::Prefab;
use super::{Hash, Node};

pub(crate) struct Lattice<'a> {
    pub(crate) grid: Grid,
    /// `WorldSpaceGrid.Cells` — indices into [`Lattice::prefabs`], `[y * count + x]`.
    pub(crate) cells: Vec<Option<usize>>,
    pub(crate) hash: Vec<Hash>,
    pub(crate) finder: PathFinder,
    pub(crate) prefabs: &'a [Prefab],
    /// `TerrainMeta.Path.Monuments`' transform positions, indexed by [`Node::monument`].
    pub(crate) monuments: &'a [Vec3],
    /// Every `PathNode` ever created. The three lists below hold indices into it, so the C#'s
    /// reference equality (`x.monument == node.monument`, `list.Remove(node)`) is index equality —
    /// and the lists stay ordered, which a per-node tag would have thrown away. The order is
    /// observable: it seeds `FindPathReversed`, whose frontier breaks equal-order ties by insertion.
    pub(crate) nodes: Vec<Node>,
    pub(crate) connected: Vec<usize>,
    pub(crate) unconnected: Vec<usize>,
    pub(crate) secondary: Vec<usize>,
    /// `list5` — the interior points of every path found so far.
    pub(crate) visited: Vec<Point>,
    /// `list2` — one `(start, end)` pair of `PathFinder` node indices per accepted path.
    pub(crate) segments: Vec<(usize, usize)>,
}

impl<'a> Lattice<'a> {
    pub(crate) fn new(grid: Grid, prefabs: &'a [Prefab], monuments: &'a [Vec3]) -> Lattice<'a> {
        let count = grid.cell_count as usize;
        Lattice {
            cells: vec![None; count * count],
            hash: vec![Hash::default(); count * count],
            // `new PathFinder(array6, diagonals: false)` — not cosmetic: it switches the neighbour
            // set and the heuristic together.
            finder: PathFinder::with_diagonals(vec![1; count * count], grid.cell_count, false),
            grid,
            prefabs,
            monuments,
            nodes: Vec::new(),
            connected: Vec::new(),
            unconnected: Vec::new(),
            secondary: Vec::new(),
            visited: Vec::new(),
            segments: Vec::new(),
        }
    }

    pub(crate) fn count(&self) -> i32 {
        self.grid.cell_count
    }

    /// `worldSpaceGrid[x, y]`.
    pub(crate) fn cell(&self, x: i32, y: i32) -> Option<&Prefab> {
        self.cells[(y * self.count() + x) as usize].map(|i| &self.prefabs[i])
    }

    pub(crate) fn cell_index(&self, x: i32, y: i32) -> Option<usize> {
        self.cells[(y * self.count() + x) as usize]
    }

    pub(crate) fn set_cell(&mut self, x: i32, y: i32, prefab: usize) {
        let index = (y * self.count() + x) as usize;
        self.cells[index] = Some(prefab);
    }

    /// The cell if it is inside the grid on that axis, mirroring the C#'s guarded lookups
    /// (`(cellPos.x > num) ? worldSpaceGrid[cellPos.x - 1, cellPos.y] : null`).
    pub(crate) fn neighbour(&self, x: i32, y: i32) -> Option<&Prefab> {
        let max = self.count() - 1;
        if x < 0 || y < 0 || x > max || y > max {
            return None;
        }
        self.cell(x, y)
    }

    pub(crate) fn hash_at(&self, p: Point) -> Hash {
        self.hash[(p.x * self.count() + p.y) as usize]
    }

    fn set_hash(&mut self, p: Point, value: Hash) {
        let index = (p.x * self.count() + p.y) as usize;
        self.hash[index] = value;
    }

    /// The two-cell hash update the stage performs in two places, verbatim. Each axis test is its
    /// own `if`, so a diagonal pair sets both.
    pub(crate) fn connect(&mut self, a: Point, b: Point) {
        let (mut ha, mut hb) = (self.hash_at(a), self.hash_at(b));
        if a.x > b.x {
            ha.west = true;
            hb.east = true;
        }
        if a.x < b.x {
            ha.east = true;
            hb.west = true;
        }
        if a.y > b.y {
            ha.south = true;
            hb.north = true;
        }
        if a.y < b.y {
            ha.north = true;
            hb.south = true;
        }
        self.set_hash(a, ha);
        self.set_hash(b, hb);
    }
}
