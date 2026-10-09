//! Which of an object's triangles a straight-down ray at each cell of its rectangle can reach.
//!
//! `Apply` casts one ray per cell and PhysX tests every triangle, so a brute-force port costs
//! cells × triangles per object — the whole of `ProcessProceduralObjects`' run time at 4500. A ray at
//! world (x, z) can only hit a triangle whose world xz footprint contains that point, so binning
//! each triangle into the cells under its padded footprint leaves the answer unchanged: the list
//! keeps ascending ordinals, and the nearest-hit tie-break (first strictly nearer wins) sees the
//! surviving triangles in the order it always did. The pad dwarfs the f32 gap between the world
//! matrix used here and PhysX's vertex-space skew, and BV4's `mGeomEpsilon` widening.

use crate::unity::physx::Object;
use crate::terrain::sample;
use crate::terrain::Terrain;

/// Metres added around each footprint, plus one cell of index slack either side.
const PAD: f64 = 0.05;

pub(crate) struct TriGrid {
    x0: i32,
    z0: i32,
    width: i32,
    cells: Vec<Vec<u32>>,
}

impl TriGrid {
    /// Over columns `x0..=x1` and rows `z0..=z1` of a `res`-wide map.
    pub(crate) fn build(object: &Object, terrain: &Terrain, res: i32, (x0, x1): (i32, i32), (z0, z1): (i32, i32)) -> TriGrid {
        let (width, height) = ((x1 - x0 + 1).max(0), (z1 - z0 + 1).max(0));
        let mut cells = vec![Vec::new(); (width * height) as usize];
        let m = &object.local_to_world;
        let world_xz = |i: u32| {
            let v = object.vertices[i as usize];
            let (x, y, z) = (v.x as f64, v.y as f64, v.z as f64);
            let row = |r: usize| m[r][0] as f64 * x + m[r][1] as f64 * y + m[r][2] as f64 * z + m[r][3] as f64;
            (row(0), row(2))
        };
        let column = |x: f64| sample::index(sample::normalize_x(terrain, x as f32), res);
        let row = |z: f64| sample::index(sample::normalize_z(terrain, z as f32), res);
        for (ordinal, tri) in object.indices.as_chunks::<3>().0.iter().enumerate() {
            let [a, b, c] = tri.map(world_xz);
            let (lo_x, hi_x) = (a.0.min(b.0).min(c.0) - PAD, a.0.max(b.0).max(c.0) + PAD);
            let (lo_z, hi_z) = (a.1.min(b.1).min(c.1) - PAD, a.1.max(b.1).max(c.1) + PAD);
            let (j0, j1) = ((column(lo_x) - 1).max(x0), (column(hi_x) + 1).min(x1));
            let (i0, i1) = ((row(lo_z) - 1).max(z0), (row(hi_z) + 1).min(z1));
            for i in i0..=i1 {
                for j in j0..=j1 {
                    cells[((i - z0) * width + (j - x0)) as usize].push(ordinal as u32);
                }
            }
        }
        TriGrid { x0, z0, width, cells }
    }

    /// The triangles a ray at column `j`, row `i` can reach, ascending.
    pub(crate) fn at(&self, i: i32, j: i32) -> &[u32] {
        &self.cells[((i - self.z0) * self.width + (j - self.x0)) as usize]
    }
}
