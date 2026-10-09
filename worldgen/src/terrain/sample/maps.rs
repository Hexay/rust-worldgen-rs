use crate::unity::{self, clamp_int, Vec3};

use super::{byte2float, index, Sampler};

impl<'a> Sampler<'a> {
    /// `TerrainSplatMap.GetSplat` — bilinear over the splat weights, unlike every other side-res
    /// map here, which point-samples. `mask` selects one channel when it is a power of two and
    /// sums the matching channels otherwise.
    pub(crate) fn get_splat_norm(&self, norm_x: f32, norm_z: f32, mask: i32) -> f32 {
        let res = self.side_res();
        let last = res - 1;
        let fx = norm_x * last as f32;
        let fz = norm_z * last as f32;
        let x0 = clamp_int(fx as i32, 0, last);
        let z0 = clamp_int(fz as i32, 0, last);
        let x1 = (x0 + 1).min(last);
        let z1 = (z0 + 1).min(last);

        let tx = fx - x0 as f32;
        let lower = unity::lerp(self.splat_at(x0, z0, mask), self.splat_at(x1, z0, mask), tx);
        let upper = unity::lerp(self.splat_at(x0, z1, mask), self.splat_at(x1, z1, mask), tx);
        unity::lerp(lower, upper, fz - z0 as f32)
    }

    fn splat_at(&self, x: i32, z: i32, mask: i32) -> f32 {
        let res = self.side_res();
        let at = |channel: i32| self.splat[((channel * res + z) * res + x) as usize] as i32;
        if mask > 0 && mask & (mask - 1) == 0 {
            return byte2float(at(mask.trailing_zeros() as i32));
        }
        let mut total = 0;
        for channel in 0..crate::terrain::SPLAT_CHANNELS as i32 {
            if (1 << channel) & mask != 0 {
                total += at(channel);
            }
        }
        unity::clamp01(byte2float(total))
    }

    /// `TerrainPlacementMap.GetBlocked`. Absent before the rail and road stages write it, and the
    /// game reads a disabled map as unblocked rather than as an error.
    pub(crate) fn get_blocked_norm(&self, norm_x: f32, norm_z: f32) -> bool {
        let Some(placement) = self.placement else { return false };
        let res = self.side_res();
        placement[(index(norm_z, res) * res + index(norm_x, res)) as usize]
    }

    /// `TerrainPlacementMap.GetBlocked(normX, normZ, radius)` — a square, not a disc, unlike the
    /// topology map's radius query.
    pub(crate) fn get_blocked_radius_norm(&self, norm_x: f32, norm_z: f32, radius: f32) -> bool {
        let Some(placement) = self.placement else { return false };
        let res = self.side_res();
        let extent = self.terrain.one_over_size_x() * radius;
        let (x_min, x_max) = (index(norm_x - extent, res), index(norm_x + extent, res));
        let (z_min, z_max) = (index(norm_z - extent, res), index(norm_z + extent, res));
        (z_min..=z_max)
            .any(|z| (x_min..=x_max).any(|x| placement[(z * res + x) as usize]))
    }

    pub(crate) fn get_topology(&self, world: Vec3) -> i32 {
        self.get_topology_norm(self.normalize_x(world.x), self.normalize_z(world.z))
    }

    pub(crate) fn get_topology_norm(&self, norm_x: f32, norm_z: f32) -> i32 {
        let res = self.side_res();
        self.topology[(index(norm_z, res) * res + index(norm_x, res)) as usize]
    }

    /// `GetBiomeMaxType` — the strongest channel, ties going to the highest index (`>=`, not `>`).
    /// The returned value is `1 << index`, so 16 is jungle.
    pub(crate) fn get_biome_max_type(&self, world: Vec3) -> i32 {
        self.get_biome_max_type_norm(self.normalize_x(world.x), self.normalize_z(world.z))
    }

    pub(crate) fn get_biome_max_type_norm(&self, norm_x: f32, norm_z: f32) -> i32 {
        biome_max_type(self.side_res(), self.biome, norm_x, norm_z)
    }
}

/// `GetBiomeMaxType` over a loose biome slice, for callers that are holding a `&mut` on one of the
/// other maps and so cannot build a [`Sampler`] — `TerrainSplatRemove` picks its destination channel
/// this way while writing the splat map.
pub(crate) fn biome_max_type(res: i32, biome: &[u8], norm_x: f32, norm_z: f32) -> i32 {
    let (x, z) = (index(norm_x, res), index(norm_z, res));
    let mut best = 0u8;
    let mut result = 0;
    for channel in 0..crate::terrain::BIOME_CHANNELS as i32 {
        let weight = biome[((channel * res + z) * res + x) as usize];
        if weight >= best {
            best = weight;
            result = channel;
        }
    }
    1 << result
}
