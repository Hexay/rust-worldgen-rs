//! `Process`'s rays, apart from its writes: a ray reads only the collider, so one object's cells
//! are cast concurrently and [`super::process`] replays the hits serially in cell order — the same
//! split as [`super::super::height`]'s, within an object rather than across them, because the
//! apply reads the height layer between objects.

use crate::stagekit::StageCtx;
use crate::terrain::sample::{self, coordinate};
use crate::terrain::Terrain;
use crate::unity::physx::convex::Hull;
use crate::unity::physx::{raycast, Object};
use crate::unity::{v3, Vec3};

use super::super::trigrid::TriGrid;

/// A rectangle smaller than this is cast inline rather than fanned out to the pool.
const INLINE_CELLS: usize = 4096;

/// The cell rectangle `Process` walks, with the ray's start height and reach.
pub(super) struct Rays {
    pub(super) x: (i32, i32),
    pub(super) z: (i32, i32),
    /// `bounds.max.y + 1f`.
    pub(super) top: f32,
    pub(super) distance: f32,
}

impl Rays {
    pub(super) fn width(&self) -> usize {
        (self.x.1 - self.x.0 + 1).max(0) as usize
    }

    /// Row-major slot of cell (`i`, `j`) in [`cast_cells`]'s result.
    pub(super) fn slot(&self, i: i32, j: i32) -> usize {
        (i - self.z.0) as usize * self.width() + (j - self.x.0) as usize
    }

    pub(super) fn origin(&self, terrain: &Terrain, res: i32, i: i32, j: i32) -> Vec3 {
        v3(
            sample::denormalize_x(terrain, coordinate(j, res)),
            self.top,
            sample::denormalize_z(terrain, coordinate(i, res)),
        )
    }
}

/// Every cell's hit y, row-major. `None` is a miss or a cell with no triangle under it; a watched
/// cell is always cast.
pub(super) fn cast_cells(
    ctx: &StageCtx,
    collider: &Object,
    hull: Option<&Hull>,
    grid: Option<&TriGrid>,
    rays: &Rays,
    watch: &[(i32, i32)],
) -> Vec<Option<f32>> {
    let width = rays.width();
    let rows = (rays.z.1 - rays.z.0 + 1).max(0) as usize;
    let mut hits: Vec<Option<f32>> = vec![None; width * rows];
    if hits.is_empty() {
        return hits;
    }
    let (terrain, res) = (ctx.terrain, ctx.terrain.height_res);
    let cast_rows = |base: usize, part: &mut [Option<f32>]| {
        for (k, row) in part.chunks_mut(width).enumerate() {
            let i = rays.z.0 + (base / width + k) as i32;
            for (c, slot) in row.iter_mut().enumerate() {
                let j = rays.x.0 + c as i32;
                let tris = grid.map(|g| g.at(i, j));
                if tris.is_some_and(<[u32]>::is_empty) && !watch.contains(&(i, j)) {
                    continue;
                }
                let origin = rays.origin(terrain, res, i, j);
                *slot = match tris {
                    Some(tris) => raycast::cast_mode(
                        collider,
                        origin,
                        v3(0.0, -1.0, 0.0),
                        rays.distance,
                        collider.scale,
                        raycast::Mode::DEFAULT,
                        Some(tris),
                    ),
                    None => super::super::spawned::cast(collider, hull, origin, rays.distance, raycast::Mode::DEFAULT),
                };
            }
        }
    };
    if hits.len() < INLINE_CELLS {
        cast_rows(0, &mut hits);
    } else {
        ctx.par.map1(&mut hits, width, cast_rows);
    }
    hits
}
