use crate::unity::physx::raycast::bv4_triangle;
use crate::terrain::Terrain;
use crate::unity::{v3, Vec3};

use super::{Mesh, WaterColliders, CELL, OCEAN_LEVEL};

impl WaterColliders {
    /// No colliders at all, for a world with no rivers — every raycast misses and returns the
    /// ocean level, which is what the game does with an empty layer 4.
    pub(crate) fn empty() -> Self {
        WaterColliders {
            mesh: Mesh::default(),
            top: 0.0,
            depth: 0.0,
            origin_x: 0.0,
            origin_z: 0.0,
            nx: 0,
            nz: 0,
            buckets: Vec::new(),
        }
    }

    pub(super) fn index(terrain: &Terrain, mesh: Mesh) -> Self {
        let origin_x = terrain.position.x;
        let origin_z = terrain.position.z;
        let nx = (terrain.extent.x / CELL).ceil() as usize + 1;
        let nz = (terrain.extent.z / CELL).ceil() as usize + 1;
        let mut buckets = vec![Vec::new(); nx * nz];
        // Bucketing only: a millimetre of slack keeps a triangle on a cell edge in both cells.
        let cell = |v: f32, origin: f32, n: usize| {
            (((v - origin) / CELL).floor() as i64).clamp(0, n as i64 - 1) as usize
        };
        for (index, t) in mesh.tris.iter().enumerate() {
            let [a, b, c] = mesh.world(index, t);
            let x0 = cell(a.x.min(b.x).min(c.x) - 1e-3, origin_x, nx);
            let x1 = cell(a.x.max(b.x).max(c.x) + 1e-3, origin_x, nx);
            let z0 = cell(a.z.min(b.z).min(c.z) - 1e-3, origin_z, nz);
            let z1 = cell(a.z.max(b.z).max(c.z) + 1e-3, origin_z, nz);
            for z in z0..=z1 {
                for x in x0..=x1 {
                    buckets[z * nx + x].push(index as u32);
                }
            }
        }
        // `TerrainMeta.Max.y` (`Position + Size`, a `Vector3` sum) and `TerrainMeta.Size.y`.
        let (top, depth) = (terrain.position.y + terrain.extent.y, terrain.extent.y);
        WaterColliders { mesh, top, depth, origin_x, origin_z, nx, nz, buckets }
    }

    /// `WaterLevel.RaycastWaterColliders(pos)`: `Physics.Raycast` from `TerrainMeta.Max.y` straight
    /// down for `TerrainMeta.Size.y` against layer 4, nearest hit, else the ocean level.
    ///
    /// Cast as PhysX does it — BV4's culled f32 triangle test in each chunk's own frame, the hit
    /// rebuilt barycentrically there and moved out by the identity pose (`impact.y + p.y`); see
    /// [`crate::unity::physx::raycast`]. An f64 barycentric over world vertices agrees to well under a
    /// millimetre but not to the bit.
    pub(crate) fn raycast(&self, pos: Vec3) -> f32 {
        let (top, depth) = (self.top, self.depth);
        if self.buckets.is_empty() {
            return OCEAN_LEVEL;
        }
        let x = ((pos.x - self.origin_x) / CELL).floor() as i64;
        let z = ((pos.z - self.origin_z) / CELL).floor() as i64;
        if x < 0 || z < 0 || x >= self.nx as i64 || z >= self.nz as i64 {
            return OCEAN_LEVEL;
        }
        let down = v3(0.0, -1.0, 0.0);
        let mut best: Option<(f32, f32)> = None;
        for &index in &self.buckets[z as usize * self.nx + x as usize] {
            let t = self.mesh.tris[index as usize];
            let (p, enlarge) = self.mesh.chunks[self.mesh.tri_chunk[index as usize] as usize];
            let origin = v3(pos.x - p.x, top - p.y, pos.z - p.z);
            let [a, b, c] = t.map(|i| self.mesh.local[i as usize]);
            // A sheet the spline reversed faces down; it is cast with its winding flipped.
            let Some((distance, impact)) =
                bv4_triangle(origin, down, [a, b, c], enlarge).or_else(|| bv4_triangle(origin, down, [a, c, b], enlarge))
            else {
                continue;
            };
            if distance >= 0.0 && distance <= depth && best.is_none_or(|(had, _)| distance < had) {
                best = Some((distance, impact.y + p.y));
            }
        }
        best.map_or(OCEAN_LEVEL, |(_, y)| y)
    }
}

impl Mesh {
    /// The triangle in world space, for bucketing only.
    fn world(&self, index: usize, t: &[u32; 3]) -> [Vec3; 3] {
        let (p, _) = self.chunks[self.tri_chunk[index] as usize];
        t.map(|i| self.local[i as usize] + p)
    }
}
