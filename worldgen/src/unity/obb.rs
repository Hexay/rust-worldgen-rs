//! `OBB` operations beyond `SqrDistance`, used by the dungeon stages and environment volumes.
//!
//! They live here rather than on [`crate::unity::gjk::Obb`] because `unity/gjk.rs` is about `SqrDistance` — the
//! one OBB operation with a designed oracle behind it — and none of these has been scored against
//! the game yet. Keeping them together makes the unverified surface of this port one file.
//!
//! **Unverified, and two of them are native.** `OBB.Intersects` takes a `Matrix4x4.inverse` of a
//! pure rotation (see [`intersects`]) and `Quaternion.FromToRotation` is an engine intrinsic, read
//! from the binary in `obb/from_to.rs` but not scored. The route to settling them is the one
//! [`crate::unity::slerp`] and [`crate::unity::gjk`] took — a `MAPX_*_TRACE` that has the game
//! answer designed inputs — and that oracle does not exist.

use crate::unity::gjk::Obb;
use crate::unity::quat::{self, Quat};
use crate::unity::{v3, Vec3};

mod from_to;

pub(crate) use from_to::from_to_rotation;

/// `OBB(Vector3 position, Vector3 size, Quaternion rotation)` — the third constructor, which takes
/// a **size** and halves it, and takes the position verbatim rather than offsetting it by a bounds
/// centre. `DungeonVolume.GetBounds` uses only this one.
pub(crate) fn obb_from_size(position: Vec3, size: Vec3, rotation: Quat) -> Obb {
    let extents = v3(size.x * 0.5, size.y * 0.5, size.z * 0.5);
    Obb::from_parts(position, extents, rotation)
}

/// `OBB.Transform(position, scale, rotation)`.
///
/// The gotcha this exists for: it rewrites `rotation`, `position` and `extents` and leaves
/// `forward`/`right`/`up` **stale**, still pointing along the pre-transform rotation. `GetPoint` and
/// `ToBounds` both read the axes, so a faithful port must not re-derive them — the same trap
/// [`Obb::from_fields`] documents for the dumped monument boxes.
pub(crate) fn transform(obb: &Obb, position: Vec3, scale: Vec3, rotation: Quat) -> Obb {
    Obb {
        rotation: obb.rotation.mul(rotation),
        position: position + rotation.rotate(quat::scale(scale, obb.position)),
        extents: quat::scale(scale, obb.extents),
        forward: obb.forward,
        right: obb.right,
        up: obb.up,
        reject: obb.reject,
    }
}

/// The axis-aligned `Bounds` of the eight corners — `OBB.ToBounds`, via `BoundsEncapsulate`.
///
/// Only `min.y` and `max.y` are ever read by the callers here, but the whole box is returned
/// because `Bounds.Encapsulate` is per-component `Min`/`Max` and splitting it would invite a
/// component-wise shortcut that is not what the C# does.
pub(crate) fn to_bounds(obb: &Obb) -> (Vec3, Vec3) {
    let x = obb.right * obb.extents.x;
    let y = obb.up * obb.extents.y;
    let z = obb.forward * obb.extents.z;

    let mut min = obb.position;
    let mut max = obb.position;
    for (sy, sx, sz) in [
        (1.0f32, 1.0f32, 1.0f32),
        (1.0, 1.0, -1.0),
        (1.0, -1.0, 1.0),
        (1.0, -1.0, -1.0),
        (-1.0, 1.0, 1.0),
        (-1.0, 1.0, -1.0),
        (-1.0, -1.0, 1.0),
        (-1.0, -1.0, -1.0),
    ] {
        let point = obb.position + y * sy + x * sx + z * sz;
        min = v3(min.x.min(point.x), min.y.min(point.y), min.z.min(point.z));
        max = v3(max.x.max(point.x), max.y.max(point.y), max.z.max(point.z));
    }
    (min, max)
}

/// `OBB.ClosestPoint` — clamp the offset along each axis, and return the target itself when it was
/// inside on all three. The `flag && flag2 && flag3` early-out matters: it returns the *input*
/// vector bit-for-bit, not the reconstructed one, which is what makes `Contains`'s `== target`
/// comparison meaningful at all.
pub(crate) fn closest_point(obb: &Obb, target: Vec3) -> Vec3 {
    let lhs = target - obb.position;
    let mut result = obb.position;
    let mut inside = [false; 3];

    for (i, (axis, extent)) in [
        (obb.right, obb.extents.x),
        (obb.up, obb.extents.y),
        (obb.forward, obb.extents.z),
    ]
    .into_iter()
    .enumerate()
    {
        let along = lhs.dot(axis);
        if along > extent {
            result = result + axis * extent;
        } else if along < -extent {
            result = result - axis * extent;
        } else {
            inside[i] = true;
            result = result + axis * along;
        }
    }

    if inside[0] && inside[1] && inside[2] {
        target
    } else {
        result
    }
}

/// `OBB.Contains` — a cheap reject on the circumscribed sphere, then the exact test.
///
/// The equality is Unity's `Vector3 ==`, which is a **squared-distance epsilon**, not a bitwise
/// compare: `(a - b).sqrMagnitude < 9.99999944E-11f`. Spelling it as `==` here would reject points
/// that the game accepts.
pub(crate) fn contains(obb: &Obb, target: Vec3) -> bool {
    if (target - obb.position).sqr_magnitude() > obb.reject {
        return false;
    }
    let closest = closest_point(obb, target);
    (closest - target).sqr_magnitude() < 9.999_999_44e-11
}

/// `OBB.Intersects(OBB)` — the fifteen-axis separating-axis test.
///
/// `Matrix4x4.Rotate(q).inverse` is spelled here as the transpose. For a pure rotation the two are
/// mathematically identical, but Unity's `inverse` is a native general 4×4 inversion and is not
/// guaranteed to return the transpose bit-for-bit. **This is the single most likely place for this
/// port to differ from the game**, and it is unmeasured.
///
/// `Mathf.Epsilon` is added to every element of the absolute matrix — that is in the C#, and it is
/// what stops a parallel-axis pair from producing a zero-width interval.
pub(crate) fn intersects(a: &Obb, b: &Obb) -> bool {
    let ra = rotation_matrix(a.rotation);
    let rb = rotation_matrix(b.rotation);
    // `matrix4x.inverse.MultiplyPoint3x4(target.position - position)` — the translation column of a
    // pure rotation is zero, so MultiplyPoint3x4 degenerates to the 3×3 product.
    let t = mul_transpose(&ra, b.position - a.position);
    let m = mul_transpose_matrix(&ra, &rb);

    let mut abs = [[0.0f32; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            abs[i][j] = m[i][j].abs() + f32::MIN_POSITIVE;
        }
    }

    let (ae, be) = ([a.extents.x, a.extents.y, a.extents.z], [b.extents.x, b.extents.y, b.extents.z]);
    let tv = [t.x, t.y, t.z];

    // A's three face axes.
    for i in 0..3 {
        if tv[i].abs() > ae[i] + be[0] * abs[i][0] + be[1] * abs[i][1] + be[2] * abs[i][2] {
            return false;
        }
    }
    // B's three face axes.
    for j in 0..3 {
        let lhs = tv[0] * m[0][j] + tv[1] * m[1][j] + tv[2] * m[2][j];
        if lhs.abs() > ae[0] * abs[0][j] + ae[1] * abs[1][j] + ae[2] * abs[2][j] + be[j] {
            return false;
        }
    }
    // The nine cross products, spelled out because the C# spells them out and the operand order
    // inside each sum is not symmetric — see the `target.extents` indices, which do not follow `j`.
    let cross_tests: [(f32, f32); 9] = [
        (
            (tv[2] * m[1][0] - tv[1] * m[2][0]).abs(),
            ae[1] * abs[2][0] + ae[2] * abs[1][0] + be[1] * abs[0][2] + be[2] * abs[0][1],
        ),
        (
            (tv[2] * m[1][1] - tv[1] * m[2][1]).abs(),
            ae[1] * abs[2][1] + ae[2] * abs[1][1] + be[0] * abs[0][2] + be[2] * abs[0][0],
        ),
        (
            (tv[2] * m[1][2] - tv[1] * m[2][2]).abs(),
            ae[1] * abs[2][2] + ae[2] * abs[1][2] + be[0] * abs[0][1] + be[1] * abs[0][0],
        ),
        (
            (tv[0] * m[2][0] - tv[2] * m[0][0]).abs(),
            ae[0] * abs[2][0] + ae[2] * abs[0][0] + be[1] * abs[1][2] + be[2] * abs[1][1],
        ),
        (
            (tv[0] * m[2][1] - tv[2] * m[0][1]).abs(),
            ae[0] * abs[2][1] + ae[2] * abs[0][1] + be[0] * abs[1][2] + be[2] * abs[1][0],
        ),
        (
            (tv[0] * m[2][2] - tv[2] * m[0][2]).abs(),
            ae[0] * abs[2][2] + ae[2] * abs[0][2] + be[0] * abs[1][1] + be[1] * abs[1][0],
        ),
        (
            (tv[1] * m[0][0] - tv[0] * m[1][0]).abs(),
            ae[0] * abs[1][0] + ae[1] * abs[0][0] + be[1] * abs[2][2] + be[2] * abs[2][1],
        ),
        (
            (tv[1] * m[0][1] - tv[0] * m[1][1]).abs(),
            ae[0] * abs[1][1] + ae[1] * abs[0][1] + be[0] * abs[2][2] + be[2] * abs[2][0],
        ),
        (
            (tv[1] * m[0][2] - tv[0] * m[1][2]).abs(),
            ae[0] * abs[1][2] + ae[1] * abs[0][2] + be[0] * abs[2][1] + be[1] * abs[2][0],
        ),
    ];
    for (lhs, rhs) in cross_tests {
        if lhs > rhs {
            return false;
        }
    }
    true
}

/// The 3×3 of `Matrix4x4.Rotate(q)`, column-major the way Unity indexes it: `m[row][col]`.
fn rotation_matrix(q: Quat) -> [[f32; 3]; 3] {
    [
        [q.rotate(v3(1.0, 0.0, 0.0)).x, q.rotate(v3(0.0, 1.0, 0.0)).x, q.rotate(v3(0.0, 0.0, 1.0)).x],
        [q.rotate(v3(1.0, 0.0, 0.0)).y, q.rotate(v3(0.0, 1.0, 0.0)).y, q.rotate(v3(0.0, 0.0, 1.0)).y],
        [q.rotate(v3(1.0, 0.0, 0.0)).z, q.rotate(v3(0.0, 1.0, 0.0)).z, q.rotate(v3(0.0, 0.0, 1.0)).z],
    ]
}

fn mul_transpose(m: &[[f32; 3]; 3], v: Vec3) -> Vec3 {
    let comp = |c: usize| m[0][c] * v.x + m[1][c] * v.y + m[2][c] * v.z;
    v3(comp(0), comp(1), comp(2))
}

fn mul_transpose_matrix(a: &[[f32; 3]; 3], b: &[[f32; 3]; 3]) -> [[f32; 3]; 3] {
    let mut out = [[0.0f32; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            out[i][j] = a[0][i] * b[0][j] + a[1][i] * b[1][j] + a[2][i] * b[2][j];
        }
    }
    out
}
