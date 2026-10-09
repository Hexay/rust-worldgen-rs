use crate::unity::Vec3;

use super::{disc_reach, index, DiscKey, Sampler, DISC_MEMO_CAP};

impl<'a> Sampler<'a> {
    /// `GetTopologyRadius`. The disc test compares a squared distance in *cells* against a radius
    /// in *metres* — reproduced as written, because the game's masks depend on it.
    pub(crate) fn get_topology_radius(&self, world: Vec3, radius: f32) -> i32 {
        self.get_topology_radius_norm(self.normalize_x(world.x), self.normalize_z(world.z), radius)
    }

    pub(crate) fn get_topology_radius_norm(&self, norm_x: f32, norm_z: f32, radius: f32) -> i32 {
        self.topology_radius_until(norm_x, norm_z, radius, 0)
    }

    /// [`Self::get_topology_radius_norm`], abandoning the walk as soon as a `stop` bit appears.
    ///
    /// The value it returns is then a PREFIX of the disc's OR and not the whole of it, so the only
    /// caller that may pass a non-zero `stop` is one whose entire question is `mask & stop != 0`.
    /// Presence is settled by a prefix; absence — `TopologyAny`, `TopologyAll` — is not, and needs
    /// every cell. `SpawnFilter::factor` is where that condition is decided.
    ///
    /// Worth the split because it is the whole cost of both `PlaceCliffsUniform` instances: their
    /// prefabs carry nothing but `TopologyNot` filters, so most calls are a reject that the first
    /// forbidden cell already decided.
    pub(crate) fn get_topology_radius_norm_until(
        &self,
        norm_x: f32,
        norm_z: f32,
        radius: f32,
        stop: i32,
    ) -> i32 {
        self.topology_radius_until(norm_x, norm_z, radius, stop)
    }

    fn topology_radius_until(&self, norm_x: f32, norm_z: f32, radius: f32, stop: i32) -> i32 {
        let res = self.side_res();
        let extent = self.terrain.one_over_size_x() * radius;

        let x_mid = index(norm_x, res);
        let z_mid = index(norm_z, res);
        let x_min = index(norm_x - extent, res);
        let x_max = index(norm_x + extent, res);
        let z_min = index(norm_z - extent, res);
        let z_max = index(norm_z + extent, res);

        // Cached only for the caller the repeats come from: a `stop` mask means a `TerrainFilter`
        // presence test, which is the 112-wide orientation search asking one disc over and over. A
        // zero `stop` is a *sweep*, which by construction cannot hit.
        //
        // **This gate measured nothing** on `GenerateErosionSplat`: the one-cell exclusion below
        // already covers the sweep that mattered. It is kept as a guard on the shape rather than for a number: a cache taxes whoever cannot
        // use it, and the next sweep caller should not have to rediscover that.
        if stop == 0 || (x_min == x_max && z_min == z_max) {
            return self
                .topology_disc_walk(res, radius, stop, x_mid, z_mid, x_min, x_max, z_min, z_max);
        }

        // The quantisation is the point: the orientation search moves `norm_x` by far less than a
        // cell, so 112 different arguments collapse onto a handful of keys.
        let key: DiscKey = (x_mid, z_mid, x_min, x_max, z_min, z_max, radius.to_bits(), stop);
        if let Some(hit) = self.disc.borrow().iter().find(|(k, _)| *k == key) {
            return hit.1;
        }
        let mask =
            self.topology_disc_walk(res, radius, stop, x_mid, z_mid, x_min, x_max, z_min, z_max);
        let mut memo = self.disc.borrow_mut();
        if memo.len() == DISC_MEMO_CAP {
            memo.pop();
        }
        memo.insert(0, (key, mask));
        mask
    }

    #[allow(clippy::too_many_arguments)]
    fn topology_disc_walk(
        &self,
        res: i32,
        radius: f32,
        stop: i32,
        x_mid: i32,
        z_mid: i32,
        x_min: i32,
        x_max: i32,
        z_min: i32,
        z_max: i32,
    ) -> i32 {
        let limit = radius * radius;
        // `disc_reach` assumes the predicate is monotone in |dx|, which needs a real comparison. A
        // NaN radius makes `!(v > limit)` true everywhere instead, so take the literal walk.
        if !limit.is_finite() {
            let mut mask = 0;
            for z in z_min..=z_max {
                let dz2 = (z - z_mid) * (z - z_mid);
                for x in x_min..=x_max {
                    let dx = x - x_mid;
                    if !(((dx * dx + dz2) as f32) > limit) {
                        mask |= self.topology[(z * res + x) as usize];
                    }
                }
            }
            return mask;
        }

        let mut mask = 0;
        for z in z_min..=z_max {
            let dz2 = (z - z_mid) * (z - z_mid);
            let reach = disc_reach(dz2, limit);
            if reach < 0 {
                continue;
            }
            let lo = x_min.max(x_mid - reach);
            let hi = x_max.min(x_mid + reach);
            if lo > hi {
                continue;
            }
            // Left as a fold: the rows are ~31 cells, so an explicit AVX2 reduce fires one block
            // and measured 3% — see docs/perf/PERF-PLACERS.md's rejected list.
            let row = (z * res + lo) as usize..=(z * res + hi) as usize;
            mask = self.topology[row].iter().fold(mask, |a, b| a | b);
            // Per row, not per cell: the rows are short enough that a per-cell test costs more in
            // branches than it saves in loads.
            if stop != 0 && mask & stop != 0 {
                return mask;
            }
        }
        mask
    }
}
