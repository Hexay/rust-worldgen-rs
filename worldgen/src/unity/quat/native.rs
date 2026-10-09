use crate::unity::{v3, Vec3};

use super::{quat, Quat};

impl Quat {
    /// `RotateVectorByQuat` — the same algebra as [`rotate`](Self::rotate), but as the engine's
    /// C++ spells it, so the three dot products round per operation instead of evaluating wide.
    ///
    /// `Transform.position` on a child is native, not managed: it is this, not the `Quaternion *
    /// Vector3` operator, that places a `TerrainPathConnect` — see `stages::road::layout::monuments`.
    pub(crate) fn rotate_native(self, point: Vec3) -> Vec3 {
        let (nx, ny, nz) = (self.x * 2.0, self.y * 2.0, self.z * 2.0);
        let (xx, yy, zz) = (self.x * nx, self.y * ny, self.z * nz);
        let (xy, xz, yz) = (self.x * ny, self.x * nz, self.y * nz);
        let (wx, wy, wz) = (self.w * nx, self.w * ny, self.w * nz);
        let (px, py, pz) = (point.x, point.y, point.z);
        v3(
            (1.0 - (yy + zz)) * px + (xy - wz) * py + (xz + wy) * pz,
            (xy + wz) * px + (1.0 - (xx + zz)) * py + (yz - wx) * pz,
            (xz - wy) * px + (yz + wx) * py + (1.0 - (xx + yy)) * pz,
        )
    }

    /// `Transform.position` of a child, one hierarchy level: `local` scaled by the parent's STORED
    /// scale, rotated, then the parent's position added — `CalculateGlobalPosition` at UnityPlayer
    /// `0x18005d3d0` (build 25129933), reached from icall 2901 `get_position_Injected`.
    ///
    /// Not [`rotate_native`](Self::rotate_native). The engine builds the rotation matrix MINUS the
    /// identity (`c0..c2`, diagonal `-2yy-2zz` with no `1 -`), adds the point back separately, and
    /// groups the sum `((c0·px + p) + (c1·py + c2·pz)) + t` in SSE with no FMA. Apply once per
    /// ancestor, child upward.
    pub(crate) fn transform_point_native(self, parent_position: Vec3, parent_scale: Vec3, local: Vec3) -> Vec3 {
        let (x, y, z, w) = (self.x, self.y, self.z, self.w);
        let p = v3(local.x * parent_scale.x, local.y * parent_scale.y, local.z * parent_scale.z);
        let c0 = v3((y * -2.0) * y - (z * 2.0) * z, (y * 2.0) * x - (z * -2.0) * w, (y * -2.0) * w - (z * -2.0) * x);
        let c1 = v3((z * -2.0) * w - (x * -2.0) * y, (z * -2.0) * z - (x * 2.0) * x, (z * 2.0) * y - (x * -2.0) * w);
        let c2 = v3((x * 2.0) * z - (y * -2.0) * w, (x * -2.0) * w - (y * -2.0) * z, (x * -2.0) * x - (y * 2.0) * y);
        v3(
            ((c0.x * p.x + p.x) + (c1.x * p.y + c2.x * p.z)) + parent_position.x,
            ((c0.y * p.x + p.y) + (c1.y * p.y + c2.y * p.z)) + parent_position.y,
            ((c0.z * p.x + p.z) + (c1.z * p.y + c2.z * p.z)) + parent_position.z,
        )
    }

    /// The same product as [`mul`](Self::mul), rounded per operation the way the engine's C++ does.
    ///
    /// The distinction is the one [`rotate_native`](Self::rotate_native) already draws, applied to
    /// the quaternion product: `Quaternion.operator*` is managed and evaluates its four-term
    /// expressions wide, but **composing a Transform hierarchy is not managed code**. Reading
    /// `Transform.rotation` on a child walks up the hierarchy inside the engine, multiplying
    /// `parent.rotation * localRotation` in `float` at every level, and that is the rotation Unity
    /// hands PhysX for an actor's pose. Use this wherever a WORLD pose is being composed from a
    /// placement and a prefab chain; use `mul` where the C# does the multiplying.
    pub(crate) fn mul_native(self, rhs: Quat) -> Quat {
        let (ax, ay, az, aw) = (self.x, self.y, self.z, self.w);
        let (bx, by, bz, bw) = (rhs.x, rhs.y, rhs.z, rhs.w);
        quat(
            aw * bx + ax * bw + ay * bz - az * by,
            aw * by + ay * bw + az * bx - ax * bz,
            aw * bz + az * bw + ax * by - ay * bx,
            aw * bw - ax * bx - ay * by - az * bz,
        )
    }
}

/// Unity's native `EulerToQuaternion`, ZXY order — the rotation is applied Z, then X, then Y.
///
/// C++, so f32 throughout with no widening: this is the one function in the file that must NOT
/// follow the Mono rules. That extends to the trig — `cos(x / 2.0f)` in C++ resolves to the `float`
/// overload, i.e. `cosf`, **not** the `(float)Math.Cos(double)` that [`unity::cos`] models for
/// `Mathf.Cos`. The two disagree by an ulp often enough to matter; see the test below.
///
/// This couples the port to the platform's single-precision libm: Rust's `f32::sin` and the game's
/// `sinf` are the same UCRT entry point on windows-msvc, and would not be on another target.
/// Gotcha: LLVM folds `f32::sin` of a *compile-time constant* in double precision, so a constant
/// angle here would not go through libm at all. Every angle in the placement stages is drawn, so
/// this never bites in anger — but do not "simplify" a call site to a literal.
///
/// Validated only in the y-only case so far (every `DecorRotate` in the corpus has zero x and z),
/// where it reduces to `(0, sin(y/2), 0, cos(y/2))`.
pub(super) fn euler_to_quaternion(x: f32, y: f32, z: f32) -> Quat {
    let half = |v: f32| ((v / 2.0).sin(), (v / 2.0).cos());
    let ((sx, cx), (sy, cy), (sz, cz)) = (half(x), half(y), half(z));
    let qx = quat(sx, 0.0, 0.0, cx);
    let qy = quat(0.0, sy, 0.0, cy);
    let qz = quat(0.0, 0.0, sz, cz);
    native_mul(native_mul(qy, qx), qz)
}

/// The quaternion product again, but in true f32 — the native body has no double intermediates.
fn native_mul(a: Quat, b: Quat) -> Quat {
    quat(
        a.w * b.x + a.x * b.w + a.y * b.z - a.z * b.y,
        a.w * b.y + a.y * b.w + a.z * b.x - a.x * b.z,
        a.w * b.z + a.z * b.w + a.x * b.y - a.y * b.x,
        a.w * b.w - a.x * b.x - a.y * b.y - a.z * b.z,
    )
}
