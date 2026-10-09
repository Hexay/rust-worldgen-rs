//! `Quaternion.FromToRotation`, read out of `UnityPlayer.dll`.

use crate::unity::lookrotation::{self, magnitude};
use crate::unity::quat::{self, Quat};
use crate::unity::{v3, Vec3};

/// `Quaternion.FromToRotation(from, to)` — `FromToQuaternionSafe`, which normalises both arguments
/// and then goes **through a 3x3 matrix**, not through a half-way vector.
///
/// ```cpp
/// Quaternionf FromToQuaternionSafe(const Vector3f& lhs, const Vector3f& rhs) {
///     float lhsMag = Magnitude(lhs), rhsMag = Magnitude(rhs);
///     if (lhsMag < Vector3f::epsilon || rhsMag < Vector3f::epsilon) return Quaternionf::identity();
///     return FromToQuaternion(lhs / lhsMag, rhs / rhsMag);   // FromToRotation(...) -> Matrix3x3f
/// }                                                          // then MatrixToQuaternion
/// ```
///
/// `Quaternion.FromToRotation` — **read, not guessed**. `FromToQuaternionSafe`, inlined into
/// `UnityEngine.Quaternion::Internal_FromToRotation_Injected`.
///
/// Resolved by docs/spec/NATIVE-READING.md's recipe against the **steamcmd** `UnityPlayer.dll` (protocol 287):
/// name string at file `0x1cb2668`, name-array index **2397**, function VA **`0x1800b6b40`**.
/// Neighbours cross-check — 2396 is `Vector3::Internal_RotateTowards_Injected`, 2398 is
/// `Quaternion::Internal_Inverse_Injected` — and 2403/2404/2407 in the same table resolve to the
/// already-known `Internal_FromEulerRad`, `Internal_ToEulerRad` and `Internal_LookRotation`.
///
/// ```text
/// fromMag = sqrt((f.x*f.x + f.y*f.y) + f.z*f.z)      // x first HERE
/// toMag   = sqrt((t.x*t.x + t.y*t.y) + t.z*t.z)
/// if (1e-5f > fromMag || 1e-5f > toMag) return identity   // 0x181f3e4f0
/// FromToRotation(&m, f / fromMag, t / toMag)         // divss, componentwise
/// return MatrixToQuaternion(m)                       // 0x180586510
/// ```
///
/// So it *does* go through a `Matrix3x3f`, and [`crate::unity::lookrotation::matrix_to_quaternion`] — the
/// same disassembled `MatrixToQuaternion` `LookRotation` ends in — is the second half of it for
/// free. See [`from_to_matrix`].
pub(crate) fn from_to_rotation(from: Vec3, to: Vec3) -> Quat {
    let (from_magnitude, to_magnitude) = (magnitude(from), magnitude(to));
    if EPSILON > from_magnitude || EPSILON > to_magnitude {
        return quat::quat(0.0, 0.0, 0.0, 1.0);
    }
    let a = v3(from.x / from_magnitude, from.y / from_magnitude, from.z / from_magnitude);
    let b = v3(to.x / to_magnitude, to.y / to_magnitude, to.z / to_magnitude);
    lookrotation::matrix_to_quaternion(&from_to_matrix(a, b))
}

/// `Vector3f::epsilon`, the zero-length guard in `FromToQuaternionSafe` — `0x181f3e4f0`, the same
/// constant `LookRotationToMatrix` uses for a degenerate axis.
const EPSILON: f32 = 1e-5;

/// The `1 - 1e-6` either side of which the matrix degenerates. **`double`, and compared in double**
/// — the disassembly does `cvtps2pd` on `e` and `comisd` against `0x181f3e8e0` / `0x181f3eef0`, so
/// the f32 rounding of `1 - 1e-6` (`0.9999989867`) is the wrong threshold and the values between the
/// two branch differently.
const PARALLEL: f64 = 0.999_999;

/// `FromToRotation(mtx, from, to)` at `0x180582a70`, both arguments already unit length.
///
/// Möller-Hughes, and the layout is column-major — `m[row + 3 * col]`, which is what
/// [`crate::unity::lookrotation::matrix_to_quaternion`] reads. Four things the published routine does not
/// say, the first the one that matters most:
///
/// 1. **`h = (1 - e) / |v|²`, by division.** Not Chen's `1 / (1 + e)`. Algebraically the same
///    (`|v|² = 1 - e²`), numerically not.
/// 2. **`e` and `|v|²` associate the y term first** — `(y + x) + z`, the same house style as
///    `Slerp`'s dot product. The magnitudes in the *wrapper* above associate x first. Two orders in
///    one call.
/// 3. **Parallel returns the identity matrix outright.** The published routine takes the
///    double-reflection arm for `|e| > 1 - eps`; this one splits the sign and only the antiparallel
///    side reflects.
/// 4. `m[4]` recomputes `h * v.y` rather than reusing an `hvy`, and there is no `hvy`.
fn from_to_matrix(from: Vec3, to: Vec3) -> [f32; 9] {
    let v = native_cross(from, to);
    let e = (from.y * to.y + from.x * to.x) + from.z * to.z;

    if f64::from(e) > PARALLEL {
        return [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
    }
    if f64::from(e) < -PARALLEL {
        return antiparallel_matrix(from);
    }

    let h = (1.0 - e) / ((v.y * v.y + v.x * v.x) + v.z * v.z);
    let hvx = v.x * h;
    let hvz = v.z * h;
    let hvxy = v.y * hvx;
    let hvxz = v.z * hvx;
    let hvyz = v.y * hvz;
    [
        v.x * hvx + e,
        v.z + hvxy,
        hvxz - v.y,
        hvxy - v.z,
        (v.y * h) * v.y + e,
        v.x + hvyz,
        v.y + hvxz,
        hvyz - v.x,
        v.z * hvz + e,
    ]
}

/// The `e < -(1 - 1e-6)` arm of `0x180582a70`, and it **is** reached — a dungeon socket attaching
/// head-on gives `e == -1`.
///
/// A 180° turn about `w = u x from`, so the matrix is **symmetric** — the disassembly `mov`s the
/// three duplicates across (`m[1] = m[3]`, `m[2] = m[6]`, `m[5] = m[7]`) instead of recomputing
/// them. As a rotation it is `2 w(x)w - I`, spelled
/// `w(x)w - from(x)from - u(x)u` because `{u, w, from}` is orthonormal.
///
/// `u` is the perpendicular to `from` in the yz plane, falling back to the xz one when `from` lies
/// along x — the `1e-6` test at `0x181f3e4cc`, *not* the wrapper's `1e-5`. Note the length is
/// **recomputed** rather than reusing the test's sum, and the normalise is a reciprocal multiply
/// where the wrapper divides. Both are in the disassembly; neither is what one would write.
fn antiparallel_matrix(from: Vec3) -> [f32; 9] {
    // Held as (x, y, z) though the registers carry them y, x, z — every sum below keeps the
    // machine's order, which is the same `(y + x) + z` house style as `e` above.
    let mut u = v3(0.0, from.z, -from.y);
    if 1e-6f32 > (u.y * u.y + u.x * u.x) + u.z * u.z {
        u = v3(-from.z, 0.0, from.x);
    }
    let inverse = 1.0 / ((u.y * u.y + u.x * u.x) + u.z * u.z).sqrt();
    let u = v3(u.x * inverse, u.y * inverse, u.z * inverse);
    let w = native_cross(u, from);

    let diagonal = |wi: f32, fi: f32, ui: f32| (wi * wi + -fi * fi) + -ui * ui;
    let off = |wa: f32, wb: f32, fa: f32, fb: f32, ua: f32, ub: f32| {
        (wa * wb + -fa * fb) + -ua * ub
    };
    let m1 = off(w.y, w.x, from.x, from.y, u.x, u.y);
    let m2 = off(w.x, w.z, from.x, from.z, u.x, u.z);
    let m5 = off(w.y, w.z, from.y, from.z, u.y, u.z);
    [
        diagonal(w.x, from.x, u.x),
        m1,
        m2,
        m1,
        diagonal(w.y, from.y, u.y),
        m5,
        m2,
        m5,
        diagonal(w.z, from.z, u.z),
    ]
}

/// The `CROSS` macro in the native routine — plain f32, unlike managed `Vector3.Cross`.
fn native_cross(a: Vec3, b: Vec3) -> Vec3 {
    v3(a.y * b.z - a.z * b.y, a.z * b.x - a.x * b.z, a.x * b.y - a.y * b.x)
}
