//! `PathList.AdjustPlacementMap` — what every road and rail layout stage writes besides its paths.
//!
//! `sample::for_each_quad` and `sample::coordinate` spell `TerrainMap.Index`/`Coordinate` narrow,
//! which is exact here because the placement map is at `splat_res`, a power of two — unlike the
//! height map, where `terrain_carve` keeps the wide spelling.

use super::PathList;
use crate::unity::quat::rot90;
use crate::terrain::sample::{coordinate, denormalize, for_each_quad, normalize_y};
use crate::unity::slerp;
use crate::terrain::Terrain;
use crate::unity::v3;

impl PathList {
    /// `AdjustPlacementMap(width)`. Walks the path in 1 m steps and blocks every placement cell
    /// inside the quad swept between consecutive cross-sections that is also within `width / 2` of
    /// the tangent *ray* at the current step — an infinite line, so the quad only bounds the work.
    /// Only ever adds: the map already holds whatever earlier stages blocked.
    pub(crate) fn adjust_placement_map(
        &self,
        width: f32,
        terrain: &Terrain,
        model: slerp::Model,
        placement: &mut [bool],
    ) {
        let res = terrain.splat_res;
        let radius = width * 0.5;
        let path = &self.path;

        let start = path.start_point();
        let mut side = rot90().rotate(path.start_tangent().xz3d().normalized());
        let mut left = start - side * radius;
        let mut right = start + side * radius;

        let limit = path.length + 1.0;
        let mut travelled = 0.0f32;
        while travelled < limit {
            let position = if self.spline {
                path.get_point_cubic_hermite(travelled)
            } else {
                path.get_point(travelled)
            };
            let tangent = path.get_tangent(travelled, model);
            side = rot90().rotate(tangent.xz3d().normalized());
            let near = position - side * radius;
            let far = position + side * radius;
            let norm_y = normalize_y(terrain, position.y);

            // `new Ray(origin, direction)` normalises the direction in the constructor.
            let direction = tangent.normalized();
            for_each_quad(terrain, res, left, right, near, far, |x: i32, z: i32| {
                let cell = denormalize(terrain, v3(coordinate(x, res), norm_y, coordinate(z, res)));
                let closest = position + direction * (cell - position).dot(direction);
                if (cell - closest).magnitude_2d() <= radius {
                    placement[(z * res + x) as usize] = true;
                }
            });

            left = near;
            right = far;
            travelled += 1.0;
        }
    }
}
