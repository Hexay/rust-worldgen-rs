//! `TerrainPath.CreateRailCostmap` and `CreateRoadCostmap`.
//!
//! Both scan `z` outer, `x` inner and write `array[x, z]`. The road map draws one
//! `SeedRandom.Range` per cell **in that scan order**, so the traversal order is part of the
//! answer, not an implementation detail; the rail map draws nothing and does not touch the seed.

use crate::terrain::sample::coordinate;
use crate::terrain::sample::Sampler;
use crate::math::seed;

/// `(int)((float)World.Size / 7.5f)` — 600 at size 4500.
pub(crate) fn resolution(size: u32) -> i32 {
    (size as f32 / 7.5) as i32
}

/// `int[res, res]` indexed `[x, z]`, the order `PathFinder.Point` assumes; `res` is
/// [`resolution`] of the sampler's terrain.
pub(crate) fn rail(sampler: &Sampler) -> Vec<i32> {
    let res = resolution(sampler.terrain.size);
    let mut map = vec![0i32; (res * res) as usize];
    for i in 0..res {
        let norm_z = coordinate(i, res);
        for j in 0..res {
            let norm_x = coordinate(j, res);
            let slope = sampler.get_slope_norm(norm_x, norm_z);
            let topology = sampler.get_topology_radius_norm(norm_x, norm_z, 5.0);
            let topology2 = sampler.get_topology_radius_norm(norm_x, norm_z, 25.0);
            map[(j * res + i) as usize] = if slope > 30.0
                || (topology & 196996) != 0
                || (topology2 & 10487296) != 0
            {
                i32::MAX
            } else if (topology & 49152) != 0 {
                5000
            } else if slope > 20.0
                || (topology & 2) != 0
                || sampler.get_blocked_radius_norm(norm_x, norm_z, 5.0)
            {
                5000
            } else if slope > 10.0 {
                1500
            } else {
                1000
            };
        }
    }
    map
}

pub(crate) fn road(sampler: &Sampler, size: u32, seed: &mut u32, trail: bool) -> Vec<i32> {
    let res = resolution(size);
    let mut map = vec![0i32; (res * res) as usize];
    for i in 0..res {
        let norm_z = coordinate(i, res);
        for j in 0..res {
            let norm_x = coordinate(j, res);
            // Drawn before any branch, so every cell consumes exactly one draw.
            let jitter = seed::range_i32(seed, 100, 200);
            let slope = sampler.get_slope_norm(norm_x, norm_z);
            let topology = sampler.get_topology_radius_norm(norm_x, norm_z, 5.0);
            let topology2 = sampler.get_topology_radius_norm(norm_x, norm_z, 15.0);
            map[(j * res + i) as usize] = if slope > 20.0
                || (topology & 196996) != 0
                || (topology2 & 10487296) != 0
            {
                i32::MAX
            } else if (topology & 49152) != 0 {
                if trail {
                    i32::MAX
                } else {
                    5000
                }
            } else if (topology & 2) != 0
                || sampler.get_blocked_radius_norm(norm_x, norm_z, 5.0)
            {
                5000
            } else {
                // Nothing stores between the multiplies, so the product truncates from the wide
                // value rather than from an f32 round of it.
                1 + (slope as f64 * slope as f64 * 10.0) as i32 + jitter
            };
        }
    }
    map
}
