//! PhysX's quaternion, matrix and bounds spellings that the raycast and the hull share.

use crate::unity::physx::Object;
use crate::unity::quat::Quat;
use crate::unity::{v3, Vec3};

/// `PxMat33(const PxQuat&)` — the columns, in PhysX's own spelling.
///
/// <!-- spec: PhysX-4.1/pxshared/include/foundation/PxMat33.h#PxMat33(PxQuat) -->
/// ```cpp
/// const float x2 = x + x;  const float y2 = y + y;  const float z2 = z + z;
/// const float xx = x2 * x; const float yy = y2 * y; const float zz = z2 * z;
/// const float xy = x2 * y; const float xz = x2 * z; const float xw = x2 * w;
/// const float yz = y2 * z; const float yw = y2 * w; const float zw = z2 * w;
/// column0 = PxVec3(1.0f - yy - zz, xy + zw, xz - yw);
/// column1 = PxVec3(xy - zw, 1.0f - xx - zz, yz + xw);
/// column2 = PxVec3(xz + yw, yz - xw, 1.0f - xx - yy);
/// ```
///
/// Equal to rotating the three basis vectors with [`rotate`], and **not** bit-equal to it: the
/// shared doubled terms round once here and separately there.
pub(crate) fn mat33_from_quat(q: Quat) -> [Vec3; 3] {
    let (x, y, z, w) = (q.x, q.y, q.z, q.w);
    let (x2, y2, z2) = (x + x, y + y, z + z);
    let (xx, yy, zz) = (x2 * x, y2 * y, z2 * z);
    let (xy, xz, xw) = (x2 * y, x2 * z, x2 * w);
    let (yz, yw, zw) = (y2 * z, y2 * w, z2 * w);
    [
        v3(1.0 - yy - zz, xy + zw, xz - yw),
        v3(xy - zw, 1.0 - xx - zz, yz + xw),
        v3(xz + yw, yz - xw, 1.0 - xx - yy),
    ]
}

/// `PxMat33Padded(const PxQuat&)` (GuSIMDHelpers.h), which is **not** [`mat33_from_quat`]: it runs
/// the SSE `QuatGetMat33V(q, c0, c1, c2)` overload, whose diagonal is `x·2x + (2w·w − 1)` rather
/// than `1 − yy − zz`. Off-diagonals agree. `V4MulAdd` is a multiply then an add on SSE2.
///
/// <!-- spec: PhysX-4.1/source/foundation/include/PsVecMathSSE.h#QuatGetMat33V -->
/// ```cpp
/// const __m128 q2 = V4Add(q, q);
/// const __m128 qw2 = V4MulAdd(q2, V4GetW(q), _mm_load_ps(minus1w));  // (2wx, 2wy, 2wz, 2ww-1)
/// column0 = V4MulAdd(v, V4GetX(q2), a0);  // a0 = (2ww-1, 2wz, -2wy)
/// column1 = V4MulAdd(v, V4GetY(q2), a1);  // a1 = (-2wz, 2ww-1, 2wx)
/// column2 = V4MulAdd(v, V4GetZ(q2), a2);  // a2 = (2wy, -2wx, 2ww-1)
/// ```
pub(crate) fn mat33_padded(q: Quat) -> [Vec3; 3] {
    let (x, y, z, w) = (q.x, q.y, q.z, q.w);
    let (x2, y2, z2, w2) = (x + x, y + y, z + z, w + w);
    let ww = w2 * w - 1.0;
    let (xw, yw, zw) = (x2 * w, y2 * w, z2 * w);
    [
        v3(x * x2 + ww, y * x2 + zw, z * x2 - yw),
        v3(x * y2 - zw, y * y2 + ww, z * y2 + xw),
        v3(x * z2 + yw, y * z2 - xw, z * z2 + ww),
    ]
}

/// `Gu::computeBounds` for a triangle mesh (GuBounds.cpp `transformNoEmptyTestV` + `inflateBounds`
/// at inflation 1): the local box as centre/extents, the centre through `PxMat33Padded(q)·diag(s)`
/// column by column, the extents as the summed absolute scaled columns. `lo`/`hi` are the mesh's
/// vertex bounds; `rotation` is normalised as the actor's stored pose is.
pub(crate) fn physx_bounds(position: Vec3, rotation: Quat, scale: Vec3, lo: Vec3, hi: Vec3) -> (Vec3, Vec3) {
    let [c0, c1, c2] = mat33_padded(quat_normalized(rotation));
    let scaled = |c: Vec3, s: f32| if scale == v3(1.0, 1.0, 1.0) { c } else { v3(c.x * s, c.y * s, c.z * s) };
    let (c0, c1, c2) = (scaled(c0, scale.x), scaled(c1, scale.y), scaled(c2, scale.z));
    let center = v3((lo.x + hi.x) * 0.5, (lo.y + hi.y) * 0.5, (lo.z + hi.z) * 0.5);
    let ext = v3((hi.x - lo.x) * 0.5, (hi.y - lo.y) * 0.5, (hi.z - lo.z) * 0.5);
    let axis = |a: f32, b: f32, c: f32, p: f32| ((a * center.x + b * center.y) + c * center.z) + p;
    let c = v3(axis(c0.x, c1.x, c2.x, position.x), axis(c0.y, c1.y, c2.y, position.y), axis(c0.z, c1.z, c2.z, position.z));
    let span = |a: f32, b: f32, c: f32| ((a * ext.x).abs() + (b * ext.y).abs()) + (c * ext.z).abs();
    let e = v3(span(c0.x, c1.x, c2.x), span(c0.y, c1.y, c2.y), span(c0.z, c1.z, c2.z));
    (sub(c, e), v3(c.x + e.x, c.y + e.y, c.z + e.z))
}

/// `PxQuat::getNormalized`, transcribed.
///
/// <!-- spec: PhysX-4.1/pxshared/include/foundation/PxQuat.h#getNormalized -->
/// ```cpp
/// const float s = 1.0f / magnitude();
/// return PxQuat(x * s, y * s, z * s, w * s);
/// // magnitude() = PxSqrt(x*x + y*y + z*z + w*w)
/// ```
///
/// The captured `Transform.rotation` is **not** a unit quaternion in f32 (`|q|² - 1` is 0 to 3 ulps),
/// and a pose PhysX renormalised and one it did not are different rotations at the ulp scale.
///
/// `magnitudeSquared` is summed pairwise, `(x²+y²)+(z²+w²)`, not left to right: a dot of `1 + 1ulp`
/// then rounds through `sqrt` to exactly 1 and leaves the quaternion untouched, while `1 + 2ulp` shrinks
/// it. The left fold is measurably wrong — `capture_pose_rules`.
fn quat_normalized(q: Quat) -> Quat {
    let mag_sq = (q.x * q.x + q.y * q.y) + (q.z * q.z + q.w * q.w);
    let s = 1.0f32 / mag_sq.sqrt();
    crate::unity::quat::quat(q.x * s, q.y * s, q.z * s, q.w * s)
}

/// The rotation PhysX actually holds for this object's actor.
///
/// **Not** the captured `Transform.rotation`: `NpRigidStatic::setGlobalPose` is
///
/// <!-- spec: PhysX-4.1/physx/src/NpRigidStatic.cpp#setGlobalPose -->
/// ```cpp
/// mRigidStatic.setActor2World(pose.getNormalized());
/// ```
///
/// and `PxTransform::getNormalized()` is `PxTransform(p, q.getNormalized())` — the position is
/// untouched and the quaternion goes through the reciprocal spelling. A `MeshCollider` on a static
/// object is a `PxRigidStatic`, so this is the call. Every consumer of the pose must use this, not
/// just the raycast: the actor holds one rotation and the reconstruction has to agree with it.
pub(crate) fn pose_rotation(object: &Object) -> Quat {
    quat_normalized(object.rotation)
}

pub(super) fn sub(a: Vec3, b: Vec3) -> Vec3 {
    v3(a.x - b.x, a.y - b.y, a.z - b.z)
}

/// `Matrix4x4.MultiplyPoint3x4` on a row-major `m[row][col]`, native f32 per operation.
#[cfg(test)]
pub(crate) fn multiply_point(m: &[[f32; 4]; 4], p: Vec3) -> Vec3 {
    let row = |r: usize| m[r][0] * p.x + m[r][1] * p.y + m[r][2] * p.z + m[r][3];
    v3(row(0), row(1), row(2))
}

/// `PxQuat::rotate`, transcribed rather than derived: the `w*w - 0.5` and the doubled components
/// round differently from the algebraically equal `v + 2*cross(q.xyz, cross(q.xyz, v) + w*v)`.
pub(crate) fn rotate(q: Quat, v: Vec3) -> Vec3 {
    let (vx, vy, vz) = (2.0 * v.x, 2.0 * v.y, 2.0 * v.z);
    let w2 = q.w * q.w - 0.5;
    let dot2 = q.x * vx + q.y * vy + q.z * vz;
    v3(
        vx * w2 + (q.y * vz - q.z * vy) * q.w + q.x * dot2,
        vy * w2 + (q.z * vx - q.x * vz) * q.w + q.y * dot2,
        vz * w2 + (q.x * vy - q.y * vx) * q.w + q.z * dot2,
    )
}

/// `PxQuat::rotateInv` — the same expression with the cross term negated, not a separate inverse.
pub(crate) fn rotate_inv(q: Quat, v: Vec3) -> Vec3 {
    let (vx, vy, vz) = (2.0 * v.x, 2.0 * v.y, 2.0 * v.z);
    let w2 = q.w * q.w - 0.5;
    let dot2 = q.x * vx + q.y * vy + q.z * vz;
    v3(
        vx * w2 - (q.y * vz - q.z * vy) * q.w + q.x * dot2,
        vy * w2 - (q.z * vx - q.x * vz) * q.w + q.y * dot2,
        vz * w2 - (q.x * vy - q.y * vx) * q.w + q.z * dot2,
    )
}
