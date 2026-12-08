//! `TerrainTopologyMap.HasTopology(normX, normZ, radius, mask)` and `GetTopologyFade` (27148878) as
//! free functions over the topology slice, so a writer holding the height map mutably can call them.

use super::{coordinate, index};
use crate::terrain::Terrain;
use crate::unity;

/// `HasTopology(normX, normZ, radius, mask)` — `GetTopologyRadius`'s disc (cells against a radius in
/// metres, as [`super::Sampler::get_topology_radius_norm`]) asked for presence only.
pub(crate) fn has_topology(terrain: &Terrain, topology: &[i32], norm_x: f32, norm_z: f32, radius: f32, mask: i32) -> bool {
    let res = terrain.splat_res;
    let extent = terrain.one_over_size_x() * radius;
    let x_mid = index(norm_x, res);
    let z_mid = index(norm_z, res);
    let limit = radius * radius;
    for z in index(norm_z - extent, res)..=index(norm_z + extent, res) {
        let dz2 = (z - z_mid) * (z - z_mid);
        for x in index(norm_x - extent, res)..=index(norm_x + extent, res) {
            let dx = x - x_mid;
            if !(((dx * dx + dz2) as f32) > limit) && topology[(z * res + x) as usize] & mask != 0 {
                return true;
            }
        }
    }
    false
}

/// `GetTopologyFade(normX, normZ, mask, distance)`: 0 on a masked cell, rising to 1 at `distance`
/// metres from the nearest one.
///
/// The game's `AnyRadius(box, radius 2n)` prefilter is omitted: the box is ±n cells, so every box cell
/// lies inside that disc and an empty prefilter is an empty loop, which also yields 1 below.
pub(crate) fn get_topology_fade(terrain: &Terrain, topology: &[i32], norm_x: f32, norm_z: f32, mask: i32, distance: f32) -> f32 {
    let res = terrain.splat_res;
    let num = index(norm_x, res);
    let num2 = index(norm_z, res);
    if topology[(num2 * res + num) as usize] & mask != 0 {
        return 0.0;
    }
    if distance <= 0.0 {
        return 1.0;
    }
    let size_x = terrain.extent.x;
    let size_z = terrain.extent.z;
    let num3 = size_x / res as f32;
    let num4 = unity::ceil_to_int(distance / num3) + 1;
    let (x_min, x_max) = ((num - num4).max(0), (num + num4).min(res - 1));
    let (z_min, z_max) = ((num2 - num4).max(0), (num2 + num4).min(res - 1));
    let mut num9 = f32::MAX;
    for i in z_min..=z_max {
        for j in x_min..=x_max {
            if topology[(i * res + j) as usize] & mask != 0 {
                // Each factor narrows at its local; the sum narrows at `Mathf.Min`'s parameter.
                let num10 = ((coordinate(j, res) as f64 - norm_x as f64) * size_x as f64) as f32;
                let num11 = ((coordinate(i, res) as f64 - norm_z as f64) * size_z as f64) as f32;
                let d2 = (num10 as f64 * num10 as f64 + num11 as f64 * num11 as f64) as f32;
                num9 = num9.min(d2);
            }
        }
    }
    unity::inverse_lerp(0.0, distance, num9.sqrt() - num3 * 0.5)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One RIVER cell at the centre of a 4500 map: 0 on it, 1 beyond `distance`, and in between the
    /// metric distance to the masked cell's centre less half a cell.
    #[test]
    fn fade_is_zero_on_the_mask_and_ramps_over_distance() {
        let terrain = Terrain::new(4500, crate::terrain::POSITION_Y);
        let res = terrain.splat_res;
        let mut topology = vec![0i32; (res * res) as usize];
        let (cx, cz) = (res / 2, res / 2);
        topology[(cz * res + cx) as usize] = 16384;
        let at = |dx: i32| (coordinate(cx + dx, res), coordinate(cz, res));
        let cell = terrain.extent.x / res as f32;

        let (x, z) = at(0);
        assert_eq!(get_topology_fade(&terrain, &topology, x, z, 16384, 8.0), 0.0);
        assert_eq!(get_topology_fade(&terrain, &topology, x, z, 1, 8.0), 1.0);
        let (x, z) = at(20);
        assert_eq!(get_topology_fade(&terrain, &topology, x, z, 16384, 8.0), 1.0);
        let (x, z) = at(3);
        let fade = get_topology_fade(&terrain, &topology, x, z, 16384, 8.0);
        let expected = (3.0 * cell - cell * 0.5) / 8.0;
        assert!((fade - expected).abs() < 1e-5, "{fade} vs {expected}");
        // The box is metres (a cell is 2.2 m at 4500), the disc test cells.
        assert!(has_topology(&terrain, &topology, x, z, 8.0, 16384));
        assert!(!has_topology(&terrain, &topology, x, z, 4.0, 16384));
    }
}
