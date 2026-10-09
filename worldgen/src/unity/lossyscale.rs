//! `Transform.lossyScale` as the engine computes it, not as a matrix decomposition reads it back.
//!
//! `diag(R(q_world)^-1 · RS_world)`, where `RS_world` is each level's `R(localRotation)·S(localScale)`
//! multiplied down the hierarchy and `q_world` the same levels' quaternion product, all in f32. On a
//! unit-scale object this lands on 1.0, 0.99999988 or 1.00000012 by rounding, and PhysX's
//! `PxMeshScale::isIdentity()` is a bitwise test, so the value picks which raycast path runs — see
//! `physx::raycast::skew_full_in`. Column magnitudes read 1.0 for all of them.

use crate::unity::quat::{quat, Quat};
use crate::unity::{v3, Vec3};

type M3 = [[f32; 3]; 3];

/// `QuaternionToMatrix`, row-major `m[row][col]`.
fn rotation(q: Quat) -> M3 {
    let (x2, y2, z2) = (q.x + q.x, q.y + q.y, q.z + q.z);
    let (xx, yy, zz) = (q.x * x2, q.y * y2, q.z * z2);
    let (xy, xz, yz) = (q.x * y2, q.x * z2, q.y * z2);
    let (wx, wy, wz) = (q.w * x2, q.w * y2, q.w * z2);
    [
        [1.0 - (yy + zz), xy - wz, xz + wy],
        [xy + wz, 1.0 - (xx + zz), yz - wx],
        [xz - wy, yz + wx, 1.0 - (xx + yy)],
    ]
}

/// Each entry is `a0·b0 + (a1·b1 + a2·b2)` — the association that reproduces the captured getters,
/// where `(a0·b0 + a1·b1) + a2·b2` and `(a0·b0 + a2·b2) + a1·b1` do not.
fn mul(a: &M3, b: &M3) -> M3 {
    std::array::from_fn(|i| std::array::from_fn(|j| a[i][0] * b[0][j] + (a[i][1] * b[1][j] + a[i][2] * b[2][j])))
}

fn scale(s: Vec3) -> M3 {
    [[s.x, 0.0, 0.0], [0.0, s.y, 0.0], [0.0, 0.0, s.z]]
}

/// `levels` top-down: the placement first (the root's rotation and scale), then each local level.
pub(crate) fn lossy_scale(levels: impl IntoIterator<Item = (Quat, Vec3)>) -> Vec3 {
    let mut rs: Option<M3> = None;
    let mut world = quat(0.0, 0.0, 0.0, 1.0);
    for (i, (q, s)) in levels.into_iter().enumerate() {
        let here = mul(&rotation(q), &scale(s));
        rs = Some(match rs {
            None => here,
            Some(parent) => mul(&parent, &here),
        });
        world = if i == 0 { q } else { world.mul_native(q) };
    }
    let Some(rs) = rs else { return v3(1.0, 1.0, 1.0) };
    let inverse = rotation(quat(-world.x, -world.y, -world.z, world.w));
    let m = mul(&inverse, &rs);
    v3(m[0][0], m[1][1], m[2][2])
}

#[cfg(all(test, feature = "oracle"))]
mod tests;
