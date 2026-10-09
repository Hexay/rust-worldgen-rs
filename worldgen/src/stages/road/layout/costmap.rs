//! `TerrainPath.CreateRoadCostmap` and the `TerrainMap` coordinate arithmetic the whole stage
//! addresses cells through.

use crate::terrain::sample::Sampler;
use crate::math::seed;
use crate::terrain::Terrain;
use crate::unity::{self, UP};

/// `TerrainPath.CreateRoadCostmap`. The RNG draw is unconditional and comes first, so the stream is
/// one `Range(100, 200)` per cell in z-major order regardless of what the cell turns out to be.
pub(crate) fn road_costmap(
    sampler: &Sampler,
    placement: &[bool],
    seed: &mut u32,
    trail: bool,
    res: i32,
) -> Vec<i32> {
    const BLOCKING: i32 = 196996;
    const BLOCKING_WIDE: i32 = 10487296;
    const MOUNTAIN: i32 = 2;
    const CLIFF_SIDE: i32 = 49152;

    let mut costmap = vec![0; (res * res) as usize];
    for z in 0..res {
        let norm_z = (z as f32 + 0.5) / res as f32;
        for x in 0..res {
            let norm_x = (x as f32 + 0.5) / res as f32;
            let jitter = seed::range_i32(seed, 100, 200);
            let slope = UP.angle(sampler.get_normal_norm(norm_x, norm_z));
            let near = sampler.get_topology_radius_norm(norm_x, norm_z, 5.0);
            let wide = sampler.get_topology_radius_norm(norm_x, norm_z, 15.0);

            let cost = if slope > 20.0 || (near & BLOCKING) != 0 || (wide & BLOCKING_WIDE) != 0 {
                i32::MAX
            } else if (near & CLIFF_SIDE) != 0 {
                if trail {
                    i32::MAX
                } else {
                    5000
                }
            } else if (near & MOUNTAIN) != 0
                || blocked_radius(sampler.terrain, placement, norm_x, norm_z, 5.0)
            {
                5000
            } else {
                1 + (slope as f64 * slope as f64 * 10.0) as i32 + jitter
            };
            costmap[(x * res + z) as usize] = cost;
        }
    }
    costmap
}

/// `TerrainPlacementMap.GetBlocked(normX, normZ, radius)` — a bounding-box test, with no disc.
pub(crate) fn blocked_radius(
    terrain: &Terrain,
    placement: &[bool],
    norm_x: f32,
    norm_z: f32,
    radius: f32,
) -> bool {
    let res = terrain.splat_res;
    let extent = terrain.one_over_size_x() * radius;
    let (x_min, x_max) = (map_index(norm_x - extent, res), map_index(norm_x + extent, res));
    let (z_min, z_max) = (map_index(norm_z - extent, res), map_index(norm_z + extent, res));
    for z in z_min..=z_max {
        for x in x_min..=x_max {
            if placement[(z * res + x) as usize] {
                return true;
            }
        }
    }
    false
}

/// `TerrainMap.Index` — truncate then clamp, scaled by `res` rather than `res - 1`.
pub(crate) fn map_index(normalized: f32, res: i32) -> i32 {
    unity::clamp_int((normalized * res as f32) as i32, 0, res - 1)
}
