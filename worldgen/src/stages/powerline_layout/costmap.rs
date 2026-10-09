//! The cost grid and the terrain helpers it samples through.

use crate::terrain::context::Context;
use crate::terrain::sample::Sampler;
use crate::unity::slerp;
use crate::terrain::Terrain;
use crate::unity::{v3, UP};

/// `TerrainPath.CreatePowerlineCostmap`'s three masks and its sample radius.
const IMPASSABLE: i32 = 10_683_780;
const EXPENSIVE: i32 = 1_628_160;
const ROAD_OR_RAIL: i32 = 514;
const RADIUS: f32 = 5.0;

/// `TerrainPath.CreatePowerlineCostmap`. Its `ref uint seed` is never read — unlike the road and
/// rail costmaps, no cell here draws a random jitter.
///
/// Stored `[x * res + y]` to match the game's `array[j, i]`, where `j` runs the x axis.
pub(super) fn costmap(sampler: &Sampler, normals: &Sampler, res: i32) -> Vec<i32> {
    let mut map = vec![0i32; (res * res) as usize];
    for z in 0..res {
        let norm_z = (z as f32 + 0.5) / res as f32;
        for x in 0..res {
            let norm_x = (x as f32 + 0.5) / res as f32;
            let slope = UP.angle(normals.get_normal(v3(norm_x, 0.0, norm_z)));
            let topology = sampler.get_topology_radius_norm(norm_x, norm_z, RADIUS);
            let at = (x * res + z) as usize;
            map[at] = if topology & IMPASSABLE != 0 {
                i32::MAX
            } else if topology & EXPENSIVE != 0
                || sampler.get_blocked_radius_norm(norm_x, norm_z, RADIUS)
            {
                2500
            } else if topology & ROAD_OR_RAIL != 0 {
                1000
            } else {
                1 + (slope * slope * 10.0) as i32
            };
        }
    }
    map
}

/// `TerrainHeightMap.GetHeight01(normX, normZ)`. [`Sampler::get_height_norm`] is the same bilinear
/// already denormalised, so the height01 it wants back is recovered rather than sampled twice.
pub(super) fn height01(sampler: &Sampler, norm_x: f32, norm_z: f32) -> f32 {
    let terrain = sampler.terrain;
    let height = sampler.get_height_norm(norm_x, norm_z);
    ((height as f64 - terrain.position.y as f64) / terrain.extent.y as f64) as f32
}

/// The two views of one snapshot a cost map needs: the real terrain, for the maps that take a
/// world scale, and the identity terrain, for `GetNormal(normX, normZ)`.
pub(super) fn sampler_pair<'a>(
    input: &'a Context,
    terrain: &'a Terrain,
    identity: &'a Terrain,
) -> (Sampler<'a>, Sampler<'a>) {
    let build = |terrain: &'a Terrain| Sampler {
        terrain,
        height: &input.height,
        topology: &input.topology,
        biome: &input.biome,
        splat: &input.splat,
        placement: input.placement.as_deref(),
        slerp: slerp::Model::default(),
        wide_normals: true,
        disc: Default::default(),
    };
    (build(terrain), build(identity))
}
