//! The per-triangle ray test, in PhysX's f32 spelling and an f64 diagnostic one.

use super::transform::sub;
use super::Arith;
use crate::unity::{cross_f32 as cross, dot_f32 as dot, Vec3};

/// `GU_CULLING_EPSILON_RAY_TRIANGLE` — `FLT_EPSILON*FLT_EPSILON`, about `1.4e-14`.
const CULLING_EPSILON: f32 = f32::EPSILON * f32::EPSILON;

/// `Gu::intersectRayTriangle` with `cull=true`, transcribed from PhysX 4.1.
///
/// <!-- spec: PhysX-4.1/geomutils/src/intersection/GuIntersectionRayTriangle.h#intersectRayTriangle -->
/// ```cpp
/// if(det<GU_CULLING_EPSILON_RAY_TRIANGLE)
///     return false;
/// const PxVec3 tvec = orig - vert0;
/// const PxReal u = tvec.dot(pvec);
/// const PxReal enlargeCoeff = enlarge*det;
/// const PxReal uvlimit = -enlargeCoeff;
/// const PxReal uvlimit2 = det + enlargeCoeff;
/// if(u<uvlimit || u>uvlimit2)
///     return false;
/// const PxVec3 qvec = tvec.cross(edge1);
/// const PxReal v = dir.dot(qvec);
/// if(v<uvlimit || (u+v)>uvlimit2)
///     return false;
/// const PxReal t = edge2.dot(qvec);
/// const PxReal inv_det = 1.0f / det;
/// at = t*inv_det;
/// au = u*inv_det;
/// av = v*inv_det;
/// ```
pub(super) fn triangle_physx_with(
    origin: Vec3,
    direction: Vec3,
    v0: Vec3,
    v1: Vec3,
    v2: Vec3,
    arith: Arith,
    enlarge: f32,
) -> Option<(f32, f32, f32)> {
    if arith == Arith::Wide {
        return triangle_wide(origin, direction, v0, v1, v2);
    }
    let edge1 = sub(v1, v0);
    let edge2 = sub(v2, v0);
    let pvec = cross(direction, edge2);
    let det = dot(edge1, pvec);
    if det < CULLING_EPSILON {
        return None;
    }
    let coeff = enlarge * det;
    let (lo, hi) = (-coeff, det + coeff);
    let tvec = sub(origin, v0);
    let u = dot(tvec, pvec);
    if u < lo || u > hi {
        return None;
    }
    let qvec = cross(tvec, edge1);
    let v = dot(direction, qvec);
    if v < lo || (u + v) > hi {
        return None;
    }
    let t = dot(edge2, qvec);
    let inv_det = 1.0f32 / det;
    Some((t * inv_det, u * inv_det, v * inv_det))
}

/// The same triangle test carried in f64, narrowing only the returned `u`/`v`.
///
/// Purely diagnostic: PhysX is f32 throughout. It says whether our answers are *farther from the
/// real value* than PhysX's — the direction of the error, not a fix for it.
fn triangle_wide(origin: Vec3, direction: Vec3, v0: Vec3, v1: Vec3, v2: Vec3) -> Option<(f32, f32, f32)> {
    let w = |v: Vec3| [v.x as f64, v.y as f64, v.z as f64];
    let (o, d, a, b, c) = (w(origin), w(direction), w(v0), w(v1), w(v2));
    let sub = |p: [f64; 3], q: [f64; 3]| [p[0] - q[0], p[1] - q[1], p[2] - q[2]];
    let cross = |p: [f64; 3], q: [f64; 3]| {
        [p[1] * q[2] - p[2] * q[1], p[2] * q[0] - p[0] * q[2], p[0] * q[1] - p[1] * q[0]]
    };
    let dot = |p: [f64; 3], q: [f64; 3]| p[0] * q[0] + p[1] * q[1] + p[2] * q[2];

    let edge1 = sub(b, a);
    let edge2 = sub(c, a);
    let pvec = cross(d, edge2);
    let det = dot(edge1, pvec);
    if det < (CULLING_EPSILON as f64) {
        return None;
    }
    let tvec = sub(o, a);
    let u = dot(tvec, pvec);
    if u < 0.0 || u > det {
        return None;
    }
    let qvec = cross(tvec, edge1);
    let v = dot(d, qvec);
    if v < 0.0 || (u + v) > det {
        return None;
    }
    let t = dot(edge2, qvec);
    let inv_det = 1.0 / det;
    Some(((t * inv_det) as f32, (u * inv_det) as f32, (v * inv_det) as f32))
}
