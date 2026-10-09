use crate::math::ulp;
use crate::unity::{clamp_int, v3, Vec2, Vec3};

use super::{denormalize_y, height01_norm, Sampler, SHORT_2_FLOAT};

impl<'a> Sampler<'a> {
    pub fn get_height(&self, world: Vec3) -> f32 {
        self.get_height_probed(world, 0, 0)
    }

    /// `GetHeight(float normX, float normZ)`. `PlaceMonuments` normalizes once and reuses the pair
    /// for the filter and the height, so going back through world coordinates would re-round it.
    pub(crate) fn get_height_norm(&self, norm_x: f32, norm_z: f32) -> f32 {
        let uv = Vec2 { x: norm_x, y: norm_z };
        denormalize_y(self.terrain, self.height01_probed(uv, 0, 0))
    }

    /// `GetHeight(int x, int z)` — the raw cell, no interpolation.
    pub(crate) fn get_height_at(&self, x: i32, z: i32) -> f32 {
        denormalize_y(self.terrain, self.height01_xz(x, z))
    }

    /// `TerrainMap.Index` — truncating, and scaled by `res` rather than `res - 1`, so only the
    /// clamp keeps the top edge in range.
    pub(crate) fn height_index(&self, normalized: f32) -> i32 {
        let res = self.height_res();
        clamp_int((normalized as f64 * res as f64) as i32, 0, res - 1)
    }

    /// `get_height` with the cell coordinates displaced by whole ulps — the same handle
    /// `get_normal_probed` gives, and for the same reason: `fx` runs into the thousands, so one
    /// ulp there dwarfs anything the interpolation can contribute.
    pub fn get_height_probed(&self, world: Vec3, dfx: i32, dfz: i32) -> f32 {
        let uv = Vec2 { x: self.normalize_x(world.x), y: self.normalize_z(world.z) };
        denormalize_y(self.terrain, self.height01_probed(uv, dfx, dfz))
    }

    /// `HeightMapData.GetHeight01` — bilinear, but with the far edge handled by suppressing the
    /// neighbour step rather than by clamping the index, so the last row samples itself twice.
    ///
    /// The weights narrow (they are `Mathf.Clamp01` arguments) and the interpolation does not.
    /// `dfx`/`dfz` displace the sampled cell, which is how the normalisation candidates are probed.
    fn height01_probed(&self, uv: Vec2, dfx: i32, dfz: i32) -> f32 {
        height01_norm(self.height, self.height_res(), ulp::nudge(uv.x, dfx), ulp::nudge(uv.y, dfz))
    }

    /// The four corner heights and two weights the bilinear blends, so candidate spellings of the
    /// blend can be scored against the oracle without reimplementing the addressing.
    pub fn height01_parts(&self, world: Vec3) -> ([f32; 4], f32, f32) {
        let res = self.height_res();
        let last = res - 1;
        let fx = self.normalize_x(world.x) as f64 * last as f64;
        let fz = self.normalize_z(world.z) as f64 * last as f64;
        let (x, z) = (fx as i32, fz as i32);
        let tx = crate::unity::clamp01((fx - x as f64) as f32);
        let tz = crate::unity::clamp01((fz - z as f64) as f32);
        let (x, z) = (clamp_int(x, 0, last), clamp_int(z, 0, last));

        let step_x = if fx < last as f64 { 1 } else { 0 };
        let step_z = if fz < last as f64 { res } else { 0 };
        let base = z * res + x;
        (
            [
                self.height01_at(base),
                self.height01_at(base + step_x),
                self.height01_at(base + step_z),
                self.height01_at(base + step_z + step_x),
            ],
            tx,
            tz,
        )
    }

    fn height01_at(&self, index: i32) -> f32 {
        self.height[index as usize] as f32 * SHORT_2_FLOAT
    }

    fn height01_xz(&self, x: i32, z: i32) -> f32 {
        self.height01_at(z * self.height_res() + x)
    }

    /// The four cell normals and the two weights `get_normal` interpolates between — exposed so a
    /// candidate `Slerp` can be solved against the game's recorded answers.
    pub fn normal_corners(&self, world: Vec3) -> ([Vec3; 4], f32, f32) {
        let uv = Vec2 { x: self.normalize_x(world.x), y: self.normalize_z(world.z) };
        let last = self.height_res() - 1;
        let fx = uv.x as f64 * last as f64;
        let fz = uv.y as f64 * last as f64;
        let x0 = clamp_int(fx as i32, 0, last);
        let z0 = clamp_int(fz as i32, 0, last);
        let x1 = (x0 + 1).min(last);
        let z1 = (z0 + 1).min(last);
        (
            [
                self.cell_normal(x0, z0),
                self.cell_normal(x1, z0),
                self.cell_normal(x0, z1),
                self.cell_normal(x1, z1),
            ],
            (fx - x0 as f64) as f32,
            (fz - z0 as f64) as f32,
        )
    }

    pub fn get_normal(&self, world: Vec3) -> Vec3 {
        self.get_normal_probed(world, 0, 0)
    }

    /// `get_normal` with the two cell coordinates displaced by whole ulps, so a miss can be
    /// attributed to the weights rather than to the corner normals. `fx` runs into the thousands,
    /// where one ulp is 2.4e-4 — enormous next to the weights it feeds.
    pub fn get_normal_probed(&self, world: Vec3, dfx: i32, dfz: i32) -> Vec3 {
        let uv = Vec2 { x: self.normalize_x(world.x), y: self.normalize_z(world.z) };
        self.get_normal_uv(uv, dfx, dfz)
    }

    /// `GetNormal(float normX, float normZ)`. The costmap builders walk the grid in normalised
    /// coordinates and never form a world position, so going through one would re-round the pair.
    pub(crate) fn get_normal_norm(&self, norm_x: f32, norm_z: f32) -> Vec3 {
        self.get_normal_uv(Vec2 { x: norm_x, y: norm_z }, 0, 0)
    }

    /// `TerrainHeightMap.GetSlope(normX, normZ)` — the angle between up and the interpolated normal.
    pub(crate) fn get_slope_norm(&self, norm_x: f32, norm_z: f32) -> f32 {
        crate::unity::UP.angle(self.get_normal_norm(norm_x, norm_z))
    }


    fn get_normal_uv(&self, uv: Vec2, dfx: i32, dfz: i32) -> Vec3 {
        let res = self.height_res();
        let last = res - 1;
        // Every step here is f32 in the game — `float num2 = uv.x * (float)num;` stores to a float
        // local, so nothing survives at double precision to be truncated or subtracted.
        let fx = ulp::nudge(uv.x * last as f32, dfx);
        let fz = ulp::nudge(uv.y * last as f32, dfz);
        let x0 = clamp_int(fx as i32, 0, last);
        let z0 = clamp_int(fz as i32, 0, last);
        let x1 = (x0 + 1).min(last);
        let z1 = (z0 + 1).min(last);

        let tx = fx - x0 as f32;
        let tz = fz - z0 as f32;
        let lower = self.slerp.slerp(self.cell_normal(x0, z0), self.cell_normal(x1, z0), tx);
        let upper = self.slerp.slerp(self.cell_normal(x0, z1), self.cell_normal(x1, z1), tx);
        self.slerp.slerp(lower, upper, tz).normalized()
    }

    /// The gradient is one-sided — both differences are taken from the same `(x-1, z-1)` corner,
    /// not centred on the cell.
    pub(crate) fn cell_normal(&self, x: i32, z: i32) -> Vec3 {
        let last = self.height_res() - 1;
        let (xl, zl) = (clamp_int(x - 1, 0, last), clamp_int(z - 1, 0, last));
        let (xr, zr) = (clamp_int(x + 1, 0, last), clamp_int(z + 1, 0, last));

        let origin = self.height01_xz(xl, zl);
        let normal = if self.wide_normals {
            let origin = origin as f64;
            let dx = (self.height01_xz(xr, zl) as f64 - origin) * 0.5;
            let dz = (self.height01_xz(xl, zr) as f64 - origin) * 0.5;
            v3((-dx) as f32, self.terrain.norm_y(), (-dz) as f32)
        } else {
            let dx = (self.height01_xz(xr, zl) - origin) * 0.5;
            let dz = (self.height01_xz(xl, zr) - origin) * 0.5;
            // `0f - num`, not `-num`: on flat ground the difference is zero, and the two spellings
            // disagree on its sign. A signed zero survives normalisation into Slerp's cross product.
            v3(0.0 - dx, self.terrain.norm_y(), 0.0 - dz)
        };
        if self.wide_normals {
            normal.normalized()
        } else {
            crate::unity::slerp::narrow_normalize(normal)
        }
    }
}
