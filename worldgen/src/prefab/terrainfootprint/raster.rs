//! The band and fan rasterisers `ForEachBandTexel` drives, and their geometry helpers.

use super::HeightMap;
use crate::terrain::sample;
use crate::unity::{self, v2, Vec2, Vec3};

/// `PlaneHeightAt` — the ring's plane, solved for y at a map cell's centre.
fn plane_height_at(normal: Vec3, center: Vec3, x: f32, z: f32) -> f32 {
    (center.y as f64
        - (normal.x as f64 * (x - center.x) as f64 + normal.z as f64 * (z - center.z) as f64)
            / normal.y as f64) as f32
}

/// `1f - magnitude / feather`, evaluated wide and narrowed once at `Clamp01`'s float parameter.
pub(super) fn feather_falloff(magnitude: f32, feather: f32) -> f32 {
    (1.0 - magnitude as f64 / feather as f64) as f32
}

/// `PlaneHeightAt(..) + offset - GetHeight(x, z)`, left wide: both callers narrow it only later.
fn plane_lift(normal: Vec3, center: Vec3, x: f32, z: f32, offset: f32, ground: f32) -> f64 {
    plane_height_at(normal, center, x, z) as f64 + offset as f64 - ground as f64
}

#[allow(clippy::too_many_arguments)]
pub(super) fn sweep_segment(
    map: &HeightMap,
    a: Vec3,
    b: Vec3,
    center: Vec3,
    normal: Vec3,
    offset: f32,
    rim: f32,
    feather: f32,
    interior_filled: bool,
    action: &mut dyn FnMut(i32, i32, f32, bool),
) {
    let inward_a = inward(a, center);
    let inward_b = inward(b, center);
    let q0 = a - inward_a * feather;
    let q1 = b - inward_b * feather;
    let q2 = a + inward_a * rim;
    let q3 = b + inward_b * rim;
    let ab = v2(b.x - a.x, b.z - a.z);
    let ab_sqr = ab.sqr_magnitude();

    for_each_quad(map, q0, q1, q2, q3, &mut |x, z| {
        let res = map.res();
        let cell_x = sample::denormalize_x(map.terrain, sample::coordinate(x, res));
        let cell_z = sample::denormalize_z(map.terrain, sample::coordinate(z, res));
        let t = if ab_sqr > 1e-06 {
            unity::clamp01(
                (v2(cell_x - a.x, cell_z - a.z).dot(ab) as f64 / ab_sqr as f64) as f32,
            )
        } else {
            0.0
        };
        let on_segment = a.lerp(b, t);
        let lhs = v2(cell_x - on_segment.x, cell_z - on_segment.z);
        let magnitude = lhs.magnitude();
        let inward_here = inward_a.lerp(inward_b, t);
        let inside = lhs.dot(v2(inward_here.x, inward_here.z)) >= 0.0;
        let weight = if !inside {
            unity::smooth_step(0.0, 1.0, unity::clamp01(feather_falloff(magnitude, feather)))
        } else if interior_filled {
            1.0
        } else {
            unity::smooth_step(1.0, 0.0, unity::clamp01(magnitude / rim))
        };
        if weight <= 0.0 {
            return;
        }
        let lift = (plane_lift(normal, center, cell_x, cell_z, offset, map.get_height(x, z))
            * weight as f64) as f32;
        if lift > 0.0 {
            action(x, z, lift, inside);
        }
    });
}

pub(super) fn fan_triangle(
    map: &HeightMap,
    center: Vec3,
    a: Vec3,
    b: Vec3,
    normal: Vec3,
    offset: f32,
    action: &mut dyn FnMut(i32, i32, f32, bool),
) {
    for_each_triangle(map, center, a, b, &mut |x, z| {
        let res = map.res();
        let cell_x = sample::denormalize_x(map.terrain, sample::coordinate(x, res));
        let cell_z = sample::denormalize_z(map.terrain, sample::coordinate(z, res));
        let lift = plane_lift(normal, center, cell_x, cell_z, offset, map.get_height(x, z)) as f32;
        if lift > 0.0 {
            action(x, z, lift, true);
        }
    });
}

/// `ForEachQuad` — reorders the corners so the winding-sensitive rasteriser sees a triangle it
/// accepts. Handing `TerrainMap.ForEach` a clockwise quad visits no cells at all, silently.
fn for_each_quad(
    map: &HeightMap,
    p0: Vec3,
    p1: Vec3,
    p2: Vec3,
    p3: Vec3,
    action: &mut dyn FnMut(i32, i32),
) {
    let res = map.res();
    if signed_area(p0, p1, p2) < 0.0 {
        sample::for_each_quad(map.terrain, res, p0, p2, p1, p3, action);
    } else {
        sample::for_each_quad(map.terrain, res, p0, p1, p2, p3, action);
    }
}

fn for_each_triangle(
    map: &HeightMap,
    p0: Vec3,
    p1: Vec3,
    p2: Vec3,
    action: &mut dyn FnMut(i32, i32),
) {
    let res = map.res();
    if signed_area(p0, p1, p2) < 0.0 {
        sample::for_each_triangle(map.terrain, res, p0, p2, p1, action);
    } else {
        sample::for_each_triangle(map.terrain, res, p0, p1, p2, action);
    }
}

fn signed_area(a: Vec3, b: Vec3, c: Vec3) -> f32 {
    ((b.x - a.x) as f64 * (c.z - a.z) as f64 - (c.x - a.x) as f64 * (b.z - a.z) as f64) as f32
}

/// `Inward` — the flattened direction from a ring point towards the ring's centre, or zero when the
/// point *is* the centre.
fn inward(point: Vec3, center: Vec3) -> Vec3 {
    let mut delta = center - point;
    delta.y = 0.0;
    if !(delta.sqr_magnitude() > 1e-06) {
        return Vec3::default();
    }
    delta.normalized()
}

/// `Vector2.Dot`, which the sweep needs and [`Vec2`] does not carry.
trait Dot2 {
    fn dot(self, other: Vec2) -> f32;
    fn sqr_magnitude(self) -> f32;
}

impl Dot2 for Vec2 {
    fn dot(self, other: Vec2) -> f32 {
        (self.x as f64 * other.x as f64 + self.y as f64 * other.y as f64) as f32
    }

    fn sqr_magnitude(self) -> f32 {
        (self.x as f64 * self.x as f64 + self.y as f64 * self.y as f64) as f32
    }
}
