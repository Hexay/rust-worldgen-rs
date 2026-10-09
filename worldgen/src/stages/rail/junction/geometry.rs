//! `RailJunction`'s private helpers. Index arithmetic stays `i32` as in the C#; points are indexed
//! after it.

use crate::stagekit::path::PathInterpolator;
use crate::unity::quat;
use crate::stages::rail::common::signed_angle;
use crate::unity::{self, Vec3, UP};

fn at(path: &PathInterpolator, index: i32) -> Vec3 {
    path.points[index as usize]
}

/// `path.Length / (float)(path.Points.Length - 1)`, stored to a `float` local.
fn node_spacing(path: &PathInterpolator) -> f32 {
    (path.length as f64 / (path.points.len() - 1) as f64) as f32
}

/// `SamplePath` — eight cubic-Hermite samples per node from `start`, wrapped on a circular path.
pub(super) fn sample_path(path: &PathInterpolator, start: i32, direction: i32, samples: &mut [Vec3]) {
    let spacing = node_spacing(path) as f64;
    for (i, sample) in samples.iter_mut().enumerate() {
        let index = start as f64 + (direction * i as i32) as f64 / 8.0;
        let mut distance = (index * spacing) as f32;
        if path.circular {
            distance = unity::repeat(distance, path.length);
        }
        *sample = path.get_point_cubic_hermite(distance);
    }
}

/// `GetSide` — signed XZ offset of `point` from the nearest sampled segment, left positive.
pub(super) fn get_side(point: Vec3, samples: &[Vec3]) -> f32 {
    let mut nearest = f32::MAX;
    let mut segment_sqr = 1.0f32;
    let mut offset = 0.0f32;
    for pair in samples.windows(2) {
        let segment = (pair[1] - pair[0]).xz3d();
        let sqr = segment.sqr_magnitude();
        if sqr == 0.0 {
            continue;
        }
        let mut lhs = (point - pair[0]).xz3d();
        lhs = lhs - segment * unity::clamp01((lhs.dot(segment) as f64 / sqr as f64) as f32);
        if lhs.sqr_magnitude() < nearest {
            nearest = lhs.sqr_magnitude();
            segment_sqr = sqr;
            offset = lhs.dot(UP.cross(segment));
        }
    }
    (offset as f64 / unity::sqrt(segment_sqr) as f64) as f32
}

/// `ShapeJunction` — blend `steps` points from `endpoint` towards a parallel offset of the parent,
/// then turn the first three out to at least half a degree of departure.
#[allow(clippy::too_many_arguments)]
pub(super) fn shape_junction(
    path: &mut PathInterpolator,
    endpoint: usize,
    direction: i32,
    side: f32,
    parent_tangent: Vec3,
    samples: &[Vec3],
    steps: usize,
    width: f32,
) {
    let endpoint = endpoint as i32;
    for i in 1..steps {
        let num = (i + 1) * 8;
        let normal = UP.cross(samples[num + 1] - samples[num - 1]).normalized();
        let t = unity::smooth_step(0.0, 1.0, (i as f64 / steps as f64) as f32);
        let target = samples[num] + normal * ((side as f64 * width as f64 * t as f64) as f32);
        let index = (endpoint + direction * i as i32) as usize;
        path.points[index] = target.lerp(path.points[index], t);
    }
    let departure = at(path, endpoint + direction) - at(path, endpoint);
    let angle = side * signed_angle(parent_tangent.xz3d(), departure.xz3d(), UP);
    if angle < 0.5 {
        let degrees = (side as f64 * (0.5 - angle as f64)) as f32;
        let turn = quat::angle_axis(degrees, UP).rotate(departure) - departure;
        for j in 1..4 {
            let t = ((j - 1) as f64 / 3.0) as f32;
            let weight = (1.0 - unity::smooth_step(0.0, 1.0, t) as f64) as f32;
            let index = (endpoint + direction * j) as usize;
            path.points[index] = path.points[index] + turn * weight;
        }
    }
}

/// `IsValidJunction`.
// The sample test is the C#'s `if (x < -0.001f) return false`, negated so a NaN side passes as there.
#[allow(clippy::too_many_arguments)]
pub(super) fn is_valid_junction(
    path: &PathInterpolator,
    parent: &PathInterpolator,
    endpoint: usize,
    attachment: i32,
    direction: i32,
    parent_direction: i32,
    side: f32,
    samples: &[Vec3],
    steps: usize,
) -> bool {
    let tangent = path.tangents[endpoint] * direction as f32;
    if tangent.angle(parent.tangents[attachment as usize] * parent_direction as f32) >= 8.0 {
        return false;
    }
    let base = at(parent, attachment);
    let mut from = parent.get_point_by_index(attachment + parent_direction) - base;
    if parent.circular && from.sqr_magnitude() == 0.0 {
        from = parent.get_point_by_index(attachment + parent_direction * 2) - base;
    }
    let endpoint = endpoint as i32;
    let to = at(path, endpoint + direction) - at(path, endpoint);
    if side * signed_angle(from, to, UP) <= 0.01 {
        return false;
    }
    if has_sharp_turns(path, endpoint as usize, direction, steps) {
        return false;
    }
    let spacing = node_spacing(path) as f64;
    (1..=(steps as i32 + 2) * 8).all(|i| {
        let index = (endpoint as f64 + (direction * i) as f64 / 8.0) as f32;
        let point = path.get_point_cubic_hermite((index as f64 * spacing) as f32);
        !(side * get_side(point, samples) < -0.001)
    })
}

/// `HasSharpTurns` — any bend over 20 degrees in the `steps` nodes from `endpoint`.
pub(super) fn has_sharp_turns(path: &PathInterpolator, endpoint: usize, direction: i32, steps: usize) -> bool {
    (1..=steps as i32).any(|i| {
        let index = endpoint as i32 + direction * i;
        let from = at(path, index) - at(path, index - direction);
        let to = at(path, index + direction) - at(path, index);
        from.angle(to) > 20.0
    })
}

/// `AreSampledPathsCrossing` — any XZ segment pair that overlaps in bounds and straddles.
pub(super) fn crossing(first: &[Vec3], second: &[Vec3]) -> bool {
    first.windows(2).any(|a| {
        second.windows(2).any(|b| {
            let (p0, p1, q0, q1) = (a[0], a[1], b[0], b[1]);
            let disjoint = unity::max(p0.x, p1.x) < unity::min(q0.x, q1.x)
                || unity::max(q0.x, q1.x) < unity::min(p0.x, p1.x)
                || unity::max(p0.z, p1.z) < unity::min(q0.z, q1.z)
                || unity::max(q0.z, q1.z) < unity::min(p0.z, p1.z);
            // The two `.y`s are `float` fields; their product is compared wide, so it cannot underflow.
            let straddles = |u: Vec3, v: Vec3, w: Vec3| {
                (u.cross(v).y as f64) * (u.cross(w).y as f64) <= 0.0
            };
            !disjoint && straddles(p1 - p0, q0 - p0, q1 - p0) && straddles(q1 - q0, p0 - q0, p1 - q0)
        })
    })
}
