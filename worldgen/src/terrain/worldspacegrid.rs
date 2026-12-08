//! `WorldSpaceGrid<T>` and its statics, from `Rust.Global.dll` — the cell lattice
//! `GenerateDungeonGrid` lays the train tunnels on.
//!
//! Only the coordinate maths is here; the cell array itself is the caller's, because the stage keeps
//! three parallel grids (prefab, path cost, connection hash) over the same lattice.
//!
//! ```csharp
//! CellCount       = CalculateCellCount(gridSize, cellSize, rounding);
//! CellCountOffset = (float)CellCount * 0.5f - 0.5f;
//! GridToWorld(c)  = ((float)c.x - CellCountOffset) * CellSize          // y is always 0
//! WorldToGrid(p)  = Clamp(RoundToInt(p.x * CellSizeInverse + CellCountOffset), 0, CellCount - 1)
//! ```
//!
//! `Mathf.Max(gridSize, 1000f)` is not cosmetic: it is why size 1000 and size 216 would both give
//! four cells, and it is the reason the lattice is 4x4 at size 1000 rather than degenerate.

use crate::unity::{clamp_int, round_to_int, v3, Vec3};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Rounding {
    #[cfg(test)]
    Up,
    Down,
}

/// `WorldSpaceGrid.CalculateCellCount`.
pub(crate) fn cell_count(grid_size: f32, cell_size: f32, rounding: Rounding) -> i32 {
    let inverse = 1.0f32 / cell_size;
    let f = (f64::from(crate::unity::max(grid_size, 1000.0)) * f64::from(inverse)) as f32;
    match rounding {
        #[cfg(test)]
        Rounding::Up => crate::unity::ceil_to_int(f),
        Rounding::Down => floor_to_int(f),
    }
}

/// `Mathf.FloorToInt` — `(int)Math.Floor((double)f)`, the floor taken in `double`.
pub(crate) fn floor_to_int(value: f32) -> i32 {
    (f64::from(value)).floor() as i32
}

/// The scalars a `WorldSpaceGrid<T>` constructor computes. The generic cell array is deliberately
/// absent — see the module docs.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Grid {
    pub(crate) cell_size: f32,
    pub(crate) cell_size_half: f32,
    pub(crate) cell_size_inverse: f32,
    pub(crate) cell_count: i32,
    pub(crate) cell_count_offset: f32,
}

impl Grid {
    pub(crate) fn new(grid_size: f32, cell_size: f32, rounding: Rounding) -> Grid {
        let count = cell_count(grid_size, cell_size, rounding);
        Grid {
            cell_size,
            cell_size_half: cell_size * 0.5,
            cell_size_inverse: 1.0 / cell_size,
            cell_count: count,
            cell_count_offset: (count as f32) * 0.5 - 0.5,
        }
    }

    /// `GridToWorldCoords` — the cell centre, on the y = 0 plane.
    pub(crate) fn grid_to_world(&self, x: i32, y: i32) -> Vec3 {
        let axis = |c: i32| ((f64::from(c as f32) - f64::from(self.cell_count_offset)) * f64::from(self.cell_size)) as f32;
        v3(axis(x), 0.0, axis(y))
    }

    /// `WorldToGridCoords` — rounds and clamps, so it always names a cell that exists.
    pub(crate) fn world_to_grid(&self, world: Vec3) -> (i32, i32) {
        let axis = |v: f32| {
            let scaled = (f64::from(v) * f64::from(self.cell_size_inverse)
                + f64::from(self.cell_count_offset)) as f32;
            clamp_int(round_to_int(scaled), 0, self.cell_count - 1)
        };
        (axis(world.x), axis(world.z))
    }
}

#[cfg(test)]
mod tests {
    use super::{cell_count, Grid, Rounding};
    use crate::formats::json::{self, Value};

    /// `CellSize` as `stages.jsonl` records it for `GenerateDungeonGrid` at both sizes.
    const CELL: f32 = 216.0;

    /// `Mathf.Max(gridSize, 1000f)` makes one kilometre the floor, so a smaller world is still 4x4.
    /// Pinned because the clamp is invisible at both live sizes and would read as a coincidence.
    #[test]
    fn the_cell_count_floors_the_world_at_one_kilometre() {
        assert_eq!(cell_count(4500.0, CELL, Rounding::Down), 20);
        assert_eq!(cell_count(1000.0, CELL, Rounding::Down), 4);
        assert_eq!(cell_count(216.0, CELL, Rounding::Down), 4);
        // `Up` is the constructor default and is *not* what GenerateDungeonGrid asks for.
        assert_eq!(cell_count(4500.0, CELL, Rounding::Up), 21);
    }

    /// `WorldToGridCoords` is a round then a clamp, so it is total: every world position names a
    /// cell, and the round trip through `GridToWorldCoords` is the identity on cell indices.
    #[test]
    fn world_to_grid_round_trips_and_clamps() {
        let grid = Grid::new(4500.0, CELL, Rounding::Down);
        assert_eq!(grid.cell_count, 20);
        assert_eq!(grid.cell_count_offset, 9.5);
        assert_eq!(grid.cell_size_half, 108.0);

        for x in 0..grid.cell_count {
            for y in 0..grid.cell_count {
                assert_eq!(grid.world_to_grid(grid.grid_to_world(x, y)), (x, y));
            }
        }
        // Off the map on both sides — the clamp, not a panic and not a negative index.
        assert_eq!(grid.world_to_grid(crate::unity::v3(-99999.0, 0.0, 99999.0)), (0, 19));
    }

    /// The lattice as the game used it, not as this module derives it.
    ///
    /// `GenerateDungeonGrid` spawns every tunnel cell at `GridToWorldCoords(cell) + offset`, and the
    /// offset is a pure y descent shared by the whole grid — so the `"Dungeon"` records in
    /// `prefabs.json` pin the lattice and the descent exactly.
    #[test]
    #[cfg_attr(not(traces), ignore = "needs MAPX_TRACES")]
    fn every_tunnel_cell_the_game_placed_sits_on_a_grid_coordinate() {
        // The descent is per world (27148878: -45 at 1000/12345, -48 at 4500/1337); one per grid.
        for (name, size) in crate::testkit::WORLDS {
            let mut y = None;
            let path = crate::testkit::port_trace(&format!("{name}/prefabs.json"));
            let text = std::fs::read_to_string(&path).unwrap();
            let parsed = json::parse(&text).unwrap();
            let grid = Grid::new(size as f32, CELL, Rounding::Down);
            let coords: Vec<f32> = (0..grid.cell_count).map(|i| grid.grid_to_world(i, 0).x).collect();
            let on_grid = |v: f32| coords.contains(&v);

            let mut matched = 0;
            for entry in parsed.array() {
                if entry.get("category").and_then(Value::string) != Some("Dungeon") {
                    continue;
                }
                let axis = |key: &str| {
                    entry.get("position").and_then(|p| p.get(key)).and_then(Value::f32).unwrap()
                };
                if on_grid(axis("x")) && on_grid(axis("z")) {
                    let first = *y.get_or_insert(axis("y"));
                    assert_eq!(axis("y"), first, "{name}: a cell landed off the common descent");
                    assert_eq!(first % 3.0, 0.0, "{name}: the descent moves in 3 m steps");
                    matched += 1;
                }
            }
            assert!(matched > 0, "{name}: no tunnel cell on the lattice — nothing was checked");
        }
    }
}
