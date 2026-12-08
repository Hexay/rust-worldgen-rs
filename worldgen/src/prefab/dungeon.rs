//! `DungeonGridInfo` — the component that makes a monument a tunnel entrance.
//!
//! It reaches the placement loop in three places, all hidden by a dump that collapses the
//! component to a `$ref`: it adds a **third clause to the reject test**, it snaps
//! the accepted position onto the dungeon grid, and it re-points the dungeon reference position that
//! `GetDistanceInfo` scores against. Sixteen prefabs carry one, including both harbours and all four
//! `entrance_bunker`s — so this is live from order 35 onward, not an edge case.

use crate::unity::quat::{self, Quat};
use crate::unity::{round_to_int, v3, Vec3};

pub(crate) mod run;
#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug)]
pub struct DungeonEntrance {
    /// The component's own world position, which is a prefab-local offset at bake time.
    pub(crate) position: Vec3,
    /// `CellSize * 2.5f`, resolved by the probe because it is a computed property.
    pub(crate) min_distance: f32,
    pub(crate) link_height: f32,
    pub(crate) link_radius: f32,
    pub(crate) cell_size: i32,
}

impl DungeonEntrance {
    /// `DungeonGridInfo.SnapPosition`. Rounds x and z onto the link grid and **ceils** y — the y
    /// axis is not symmetric with the other two.
    pub(crate) fn snap(&self, pos: Vec3) -> Vec3 {
        let axis = |v: f32, step: f32| (f64::from(round_to_int(v / step)) * f64::from(step)) as f32;
        v3(
            axis(pos.x, self.link_radius),
            (f64::from(ceil_to_int(pos.y / self.link_height)) * f64::from(self.link_height)) as f32,
            axis(pos.z, self.link_radius),
        )
    }

    /// The anchor the snap is measured at: the entrance component's position carried out to world
    /// space through the candidate's rotation and scale.
    pub(crate) fn anchor(&self, pos: Vec3, rot: Quat, scale: Vec3) -> Vec3 {
        pos + rot.rotate(quat::scale(scale, self.position))
    }

    /// `DungeonGridInfo.IsValidSpawnPosition` — the third and last place the component enters the
    /// placement loop, run on the *snapped* anchor.
    ///
    /// It rejects a monument whose dungeon volume sits within 3 m, in **both** x and z, of the
    /// nearest `CellSize` grid node — the node a tunnel link would occupy. It can only reject, and
    /// rarely does.
    ///
    /// The game measures the volume centre, `GetComponentInChildren<DungeonVolume>().GetBounds(pos,
    /// Quaternion.identity).position` — i.e. `pos + localRotation * bounds.center + localPosition`,
    /// with the candidate's own rotation and scale deliberately absent. The dump resolves the
    /// `DungeonGridInfo` to five scalars and carries no `DungeonVolume`, so that fixed offset is
    /// **not captured**; this takes it as zero. Not a guess left untested: the recorded score stream
    /// pins it (see `tests.rs`), and an offset past 3 m on either axis breaks that.
    ///
    /// 27148878 added the edge cells: on the outermost grid line only the axis along it is tested,
    /// and a corner node always rejects.
    ///
    /// <!-- spec: Assembly-CSharp/DungeonGridInfo#IsValidSpawnPosition -->
    /// ```csharp
    /// float num = (float)(WorldSpaceGrid.CalculateCellCount(TerrainMeta.Size.x, CellSize, WorldSpaceGrid.RoundingMode.Down) - 1) * 0.5f * (float)CellSize;
    /// bool flag = Mathf.Abs(vector.x) >= num;
    /// bool flag2 = Mathf.Abs(vector.z) >= num;
    /// if (flag && flag2) { return false; }
    /// if (flag) { return Mathf.Abs(vector2.z) > 3f; }
    /// if (flag2) { return Mathf.Abs(vector2.x) > 3f; }
    /// ```
    pub(crate) fn is_valid_spawn_position(&self, pos: Vec3, world_size: f32) -> bool {
        let cell = self.cell_size as f32;
        let (cx, cz) = closest_grid_cell(pos.x, pos.z, world_size, cell);
        let edge = (cell_count(world_size, cell) - 1) as f32 * 0.5 * cell;
        let (dx, dz) = ((pos.x - cx).abs(), (pos.z - cz).abs());
        match (cx.abs() >= edge, cz.abs() >= edge) {
            (true, true) => false,
            (true, false) => dz > 3.0,
            (false, true) => dx > 3.0,
            (false, false) => dx > 3.0 || dz > 3.0,
        }
    }
}

/// `Mathf.CeilToInt` — `(int)Math.Ceiling((double)f)`, so the ceiling is taken in double and the
/// cast truncates toward zero.
fn ceil_to_int(value: f32) -> i32 {
    f64::from(value).ceil() as i32
}

/// `Mathf.FloorToInt`.
fn floor_to_int(value: f32) -> i32 {
    f64::from(value).floor() as i32
}

/// `WorldSpaceGrid.CalculateCellCount` with `RoundingMode.Down`. `Mathf.Max(gridSize, 1000f)` is a
/// floor on the *grid*, not the map: below 1000 the cell count stops shrinking.
fn cell_count(grid_size: f32, cell_size: f32) -> i32 {
    let num = 1.0f32 / cell_size;
    floor_to_int((f64::from(grid_size.max(1000.0)) * f64::from(num)) as f32)
}

/// `WorldSpaceGrid.ClosestGridCell` with `RoundingMode.Down`. Returns only x and z; the y the game
/// builds is always zero and the caller never reads it.
fn closest_grid_cell(x: f32, z: f32, grid_size: f32, cell_size: f32) -> (f32, f32) {
    let num = 1.0f32 / cell_size;
    let count = cell_count(grid_size, cell_size);
    let half = (f64::from(count as f32) * 0.5 - 0.5) as f32;
    let index = |v: f32| {
        round_to_int((f64::from(v) * f64::from(num) + f64::from(half)) as f32).clamp(0, count - 1)
    };
    let axis = |i: i32| ((f64::from(i as f32) - f64::from(half)) * f64::from(cell_size)) as f32;
    (axis(index(x)), axis(index(z)))
}
