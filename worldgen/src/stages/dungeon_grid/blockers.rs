//! `DungeonGridBlocker` support (new in 27148878): the `blockerCells` grid and the three local
//! functions of `GenerateDungeonGrid.Process` that read it — `IsNearEntrance`, `IsDeadEnd` and
//! `RampCrossesBlocker`. None of them draws from the seed.
//!
//! <!-- spec: Assembly-CSharp/GenerateDungeonGrid#Process -->
//! ```csharp
//! blockerCells = new bool[cellCount, cellCount];
//! if ((bool)TerrainMeta.Path)
//! {
//! 	foreach (DungeonGridBlocker dungeonGridBlocker in TerrainMeta.Path.DungeonGridBlockers)
//! 	{
//! 		OBB bounds = dungeonGridBlocker.GetBounds();
//! 		for (int k = 0; k < cellCount; k++)
//! 		{
//! 			for (int l = 0; l < cellCount; l++)
//! 			{
//! 				OBB target = new OBB(grid.GridToWorldCoords(new Vector2i(l, k)), new Vector3(grid.CellSize, 1f, grid.CellSize), Quaternion.identity);
//! 				if (bounds.Intersects2D(target))
//! 				{
//! 					blockerCells[l, k] = true;
//! 					if (!IsNearEntrance(l, k))
//! 					{
//! 						costmap[l, k] = int.MaxValue;
//! 					}
//! 				}
//! 			}
//! 		}
//! 	}
//! }
//! ```
#![allow(clippy::tabs_in_doc_comments)]

use std::collections::{HashSet, VecDeque};

use crate::stagekit::dungeon::runfile;
use crate::stagekit::pathfinder::point;
use crate::terrain::worldspacegrid::Grid;
use crate::unity::obb::obb_from_size;
use crate::unity::quat::IDENTITY;
use crate::unity::{v3, Vec3};

use super::geometry::intersects_2d;
use super::lattice::Lattice;

pub(crate) struct Blockers {
    count: i32,
    /// `bool[,] blockerCells`, indexed `[x, y]` like the cost map.
    cells: Vec<bool>,
    /// `grid.WorldToGridCoords(entrance.transform.position)` for every `DungeonGridEntrances` entry,
    /// whatever its connection type.
    entrances: Vec<(i32, i32)>,
}

impl Blockers {
    /// Marks every cell a blocker's OBB touches in 2D and closes it in the cost map, except within
    /// one cell of an entrance. Runs right after the cost map is set to 1.
    pub(crate) fn mark_and_close(
        lattice: &mut Lattice,
        blockers: &[runfile::Blocker],
        entrances: &[runfile::Entrance],
    ) -> Blockers {
        let count = lattice.count();
        let grid = lattice.grid;
        let mut out = Blockers {
            count,
            cells: vec![false; (count * count) as usize],
            entrances: entrances.iter().map(|e| grid.world_to_grid(e.position)).collect(),
        };
        let size = v3(grid.cell_size, 1.0, grid.cell_size);
        for blocker in blockers {
            let bounds = blocker.obb();
            for k in 0..count {
                for l in 0..count {
                    let target = obb_from_size(grid.grid_to_world(l, k), size, IDENTITY);
                    if intersects_2d(&bounds, &target) {
                        out.cells[(l * count + k) as usize] = true;
                        if !out.is_near_entrance(l, k, 1) {
                            lattice.finder.set_cost(point(l, k), i32::MAX);
                        }
                    }
                }
            }
        }
        out
    }

    pub(crate) fn is_empty(&self) -> bool {
        !self.cells.contains(&true)
    }

    fn at(&self, x: i32, y: i32) -> bool {
        self.cells[(x * self.count + y) as usize]
    }

    /// `IsNearEntrance(x, z, distance)` — Manhattan distance in cells.
    fn is_near_entrance(&self, x: i32, z: i32, distance: i32) -> bool {
        self.entrances.iter().any(|&(ex, ez)| (ex - x).abs() + (ez - z).abs() <= distance)
    }

    /// `IsDeadEnd(x, z)`: closed (off-grid or `int.MaxValue`), or a blocker cell from which a BFS
    /// through blocker cells reaches no open non-blocker cell. Reads the cost map as it stands, so
    /// stations placed earlier in the loop count as closed.
    pub(crate) fn is_dead_end(&self, lattice: &Lattice, x: i32, z: i32) -> bool {
        let max = self.count - 1;
        let closed = |x: i32, z: i32| {
            !(x >= 0 && x <= max && z >= 0 && z <= max) || !lattice.finder.is_walkable(point(x, z))
        };
        if closed(x, z) {
            return true;
        }
        if !self.at(x, z) {
            return false;
        }
        let mut seen = HashSet::new();
        let mut queue = VecDeque::from([(x, z)]);
        while let Some((x, z)) = queue.pop_front() {
            if seen.insert((x, z)) && !closed(x, z) && !self.is_near_entrance(x, z, 0) {
                if !self.at(x, z) {
                    return false;
                }
                queue.extend([(x - 1, z), (x + 1, z), (x, z - 1), (x, z + 1)]);
            }
        }
        true
    }

    /// `RampCrossesBlocker` — 11 lerp samples from the cell centre (no descent offset) to the
    /// centre plus each `TerrainPathConnect`'s prefab-space position, in `GetComponentsInChildren`
    /// order.
    pub(crate) fn ramp_crosses(&self, grid: Grid, cell: (i32, i32), connects: &[Vec3]) -> bool {
        let from = grid.grid_to_world(cell.0, cell.1);
        connects.iter().any(|&connect| {
            (0..=10).any(|i| {
                // `(float)num26 / 10f` is a float argument, so it narrows before `Lerp` sees it.
                let t = (f64::from(i as f32) / 10.0) as f32;
                let (x, y) = grid.world_to_grid(from.lerp(from + connect, t));
                self.at(x, y)
            })
        })
    }
}
