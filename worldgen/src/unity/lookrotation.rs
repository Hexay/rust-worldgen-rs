//! `Quaternion.LookRotation` and the two Unity helpers `DecorAlign` reaches it through.
//!
//! `LookRotation` is an InternalCall — `UnityEngine.Quaternion::Internal_LookRotation_Injected`,
//! icall index 2407, `UnityPlayer.dll` VA `0x1800b7020`. So it is **native C++, true f32**, not
//! Mono: no expression here widens to f64, and the associations below are the ones the disassembly
//! emits rather than the ones the algorithm implies. See docs/spec/NATIVE-READING.md for the address recipe.
//!
//! The native side is two functions: `LookRotationToMatrix` (`0x180582ec0`) builds an orthonormal
//! basis and reports failure, then `MatrixToQuaternion` (`0x180586510`) runs Shepperd's method and
//! normalises. `Vector3.Cross`, `Vector3.Lerp` and `Vector3.operator==` stay managed, so they narrow
//! at their float locals in the usual way — [`Vec3::cross`] and [`Vec3::lerp`]. Spelling the cross
//! in f32 costs a ulp on the DecorAlign rotations.

use crate::unity::quat::Quat;
use crate::unity::{v3, Vec3};

/// `Vector3.kEpsilon`, and the same value the native basis test uses for a degenerate axis.
const EPSILON: f32 = 1e-5;
/// The native orthonormality tolerance — how far `|up x forward|²` may sit from 1.
const ORTHO_TOLERANCE: f32 = 1e-6;

/// `Vector3.operator==`, which is a **distance test, not an equality test**: two vectors within
/// ~1e-5 compare equal. `DecorAlign` branches on `normal == Vector3.up`, so a nearly-flat tile takes
/// the same path as an exactly flat one.
pub(crate) fn approx_eq(a: Vec3, b: Vec3) -> bool {
    // `num`..`num3` are float locals and narrow; the three products and two sums that follow are
    // one expression stored into a fourth float local, so they evaluate wide and narrow once.
    let (dx, dy, dz) = (a.x - b.x, a.y - b.y, a.z - b.z);
    let d = (f64::from(dx) * f64::from(dx) + f64::from(dy) * f64::from(dy) + f64::from(dz) * f64::from(dz)) as f32;
    d < 9.9999994E-11
}

/// Length, associated as the disassembly emits it: `(x*x + y*y) + z*z`, then `sqrtss`.
///
/// Public because `unity::obb` transcribes `FromToQuaternionSafe`, which reads
/// the same length the same way — a second spelling of this would be a second rounding.
pub(crate) fn magnitude(v: Vec3) -> f32 {
    (v.x * v.x + v.y * v.y + v.z * v.z).sqrt()
}

/// `LookRotationToMatrix`. Columns are `[right | up | forward]`, stored as three consecutive
/// triples. `None` is the native `return false`, which the caller answers with its own fallback.
///
/// Divides each component by the magnitude rather than multiplying by a reciprocal — `divss`, not
/// `mulss` against an `rcpss`. The two disagree in the last ulp.
fn look_rotation_to_matrix(forward: Vec3, up: Vec3) -> Option<[f32; 9]> {
    let mag = magnitude(forward);
    if EPSILON > mag {
        return None;
    }
    let f = v3(forward.x / mag, forward.y / mag, forward.z / mag);

    // cross(up, f), but emitted as the negation of cross(f, up) — same products, same order.
    let r = v3(
        f.z * up.y - f.y * up.z,
        f.x * up.z - f.z * up.x,
        f.y * up.x - f.x * up.y,
    );
    let r_mag = magnitude(r);
    if EPSILON > r_mag {
        return None;
    }
    let r = v3(r.x / r_mag, r.y / r_mag, r.z / r_mag);

    let u = v3(
        f.y * r.z - f.z * r.y,
        f.z * r.x - f.x * r.z,
        f.x * r.y - f.y * r.x,
    );

    // The basis is rejected if it is not orthonormal to within 1e-6 — `u` is a cross of two unit
    // vectors, so this fires when `f` and `r` are near-parallel and the earlier length tests passed.
    let off = (u.x * u.x + u.y * u.y + u.z * u.z) - 1.0;
    if !(ORTHO_TOLERANCE >= off.abs()) {
        return None;
    }

    Some([r.x, r.y, r.z, u.x, u.y, u.z, f.x, f.y, f.z])
}

/// `MatrixToQuaternion` — Shepperd's method, then a divide-normalise.
///
/// The branch is on the trace being positive; otherwise it pivots on the largest diagonal entry and
/// walks the `nxt = [1, 2, 0]` permutation. Both arms end in the same normalise.
///
/// Public for the same reason as [`magnitude`]: `FromToRotation` ends in this exact routine
/// (`0x180586510`), so `unity::obb` calls it rather than transcribing it twice.
pub(crate) fn matrix_to_quaternion(m: &[f32; 9]) -> Quat {
    let mut q = [0.0f32; 4];
    let trace = m[4] + m[0] + m[8];
    if trace > 0.0 {
        let s = (trace + 1.0).sqrt();
        q[3] = s * 0.5;
        let s = 0.5 / s;
        q[0] = (m[5] - m[7]) * s;
        q[1] = (m[6] - m[2]) * s;
        q[2] = (m[1] - m[3]) * s;
    } else {
        const NXT: [usize; 3] = [1, 2, 0];
        let mut i = 0;
        if m[4] > m[0] {
            i = 1;
        }
        if m[8] > m[i * 4] {
            i = 2;
        }
        let (j, k) = (NXT[i], NXT[NXT[i]]);
        let s = (m[i * 4] - m[j * 4] - m[k * 4] + 1.0).sqrt();
        q[i] = s * 0.5;
        let s = 0.5 / s;
        q[3] = (m[j * 3 + k] - m[k * 3 + j]) * s;
        q[j] = (m[i * 3 + j] + m[j * 3 + i]) * s;
        q[k] = (m[i * 3 + k] + m[k * 3 + i]) * s;
    }

    let n = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    Quat { x: q[0] / n, y: q[1] / n, z: q[2] / n, w: q[3] / n }
}

/// `Quaternion.LookRotation(forward, up)`.
///
/// TODO: when the basis fails, the native code retries through `0x180582a70` with the normalised
/// forward and world up, and only then falls back to identity. That path is unread — it needs a
/// candidate that reaches it, and none in the corpus does. Returning identity here is the native
/// behaviour only for the *second* failure.
pub(crate) fn look_rotation(forward: Vec3, up: Vec3) -> Quat {
    match look_rotation_to_matrix(forward, up) {
        Some(m) => matrix_to_quaternion(&m),
        None => Quat { x: 0.0, y: 0.0, z: 0.0, w: 1.0 },
    }
}

/// `QuaternionEx.LookRotationForcedUp`. Re-orthogonalises `forward` against `up` before handing
/// both to `LookRotation`, so the returned rotation's up axis is exactly the one asked for.
pub(crate) fn look_rotation_forced_up(forward: Vec3, up: Vec3) -> Quat {
    if approx_eq(forward, up) {
        return look_rotation(up, v3(0.0, 1.0, 0.0));
    }
    let rhs = forward.cross(up);
    look_rotation(up.cross(rhs), up)
}
