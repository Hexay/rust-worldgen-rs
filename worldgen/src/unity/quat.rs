//! `UnityEngine.Quaternion`, to the same precision rules as [`crate::unity`].
//!
//! Two regimes meet here. The operators are managed C#, so they follow the four narrowing points;
//! `Euler` is not — it hands off to the native `EulerToQuaternion`, which is C++ and genuinely
//! 32-bit throughout. See docs/guides/BIT-EXACT-METHOD.md on the three float regimes.

use crate::unity::{v3, Vec3};

mod atan2;
mod euler;
mod native;

#[cfg(test)]
use euler::asinf;
use native::euler_to_quaternion;

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quat {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub w: f32,
}

pub const IDENTITY: Quat = Quat { x: 0.0, y: 0.0, z: 0.0, w: 1.0 };

pub fn quat(x: f32, y: f32, z: f32, w: f32) -> Quat {
    Quat { x, y, z, w }
}

impl Quat {
    /// `Quaternion.Euler(float, float, float)`. The three degree-to-radian products narrow at the
    /// store into the `Vector3`'s fields, then the native body takes over.
    pub fn euler(x: f32, y: f32, z: f32) -> Quat {
        let radians = |degrees: f32| (degrees as f64 * (std::f32::consts::PI / 180.0) as f64) as f32;
        euler_to_quaternion(radians(x), radians(y), radians(z))
    }

    /// `NormalizeSafe` at `0x1800575b0`: `((x*x + y*y) + z*z) + w*w`, `sqrtss`, and the identity
    /// quaternion when the magnitude falls below 1e-5 (`0x3727c5ac`).
    pub(crate) fn normalize_safe(self) -> Quat {
        let magnitude_sq = ((self.x * self.x + self.y * self.y) + self.z * self.z) + self.w * self.w;
        let magnitude = magnitude_sq.sqrt();
        if 1e-05f32 > magnitude {
            return IDENTITY;
        }
        quat(self.x / magnitude, self.y / magnitude, self.z / magnitude, self.w / magnitude)
    }

    /// The normalise a Transform applies when it STORES a rotation — `Instantiate`'s
    /// SetPositionAndRotation (`0x18005dd74`) and the `rotation`/`localRotation` setters alike.
    /// SSE, and not [`Self::normalize_safe`]: each lane sums its own squares in a rotated order
    /// (x and z share one, y and w another), `sqrtps`, `divps`, and a lane whose dot is not above
    /// 1e-30 becomes 0.
    pub(crate) fn normalize_on_store(self) -> Quat {
        let (a, b, c, d) = (self.x * self.x, self.y * self.y, self.z * self.z, self.w * self.w);
        let lane = |v: f32, dot: f32| if 1e-30 < dot { v / dot.sqrt() } else { 0.0 };
        let xz = (c + d) + (a + b);
        let yw = (d + a) + (b + c);
        quat(lane(self.x, xz), lane(self.y, yw), lane(self.z, xz), lane(self.w, yw))
    }

    /// `operator *(Quaternion, Quaternion)`. Each component is one store into a `float` field, so
    /// the four-term expression evaluates wide and rounds exactly once.
    // A named call, not `*`: every site is a C# operator whose wide evaluation must stay visible.
    #[allow(clippy::should_implement_trait)]
    pub(crate) fn mul(self, rhs: Quat) -> Quat {
        let (a, b) = (self.wide(), rhs.wide());
        let (ax, ay, az, aw) = a;
        let (bx, by, bz, bw) = b;
        quat(
            (aw * bx + ax * bw + ay * bz - az * by) as f32,
            (aw * by + ay * bw + az * bx - ax * bz) as f32,
            (aw * bz + az * bw + ax * by - ay * bx) as f32,
            (aw * bw - ax * bx - ay * by - az * bz) as f32,
        )
    }

    /// `operator *(Quaternion, Vector3)`. Unlike the quaternion product this one *does* round in
    /// the middle: the twelve products are `float` locals.
    pub(crate) fn rotate(self, point: Vec3) -> Vec3 {
        let two = |v: f32| (v as f64 * 2.0) as f32;
        let (nx, ny, nz) = (two(self.x), two(self.y), two(self.z));
        let product = |a: f32, b: f32| (a as f64 * b as f64) as f32;
        let xx = product(self.x, nx) as f64;
        let yy = product(self.y, ny) as f64;
        let zz = product(self.z, nz) as f64;
        let xy = product(self.x, ny) as f64;
        let xz = product(self.x, nz) as f64;
        let yz = product(self.y, nz) as f64;
        let wx = product(self.w, nx) as f64;
        let wy = product(self.w, ny) as f64;
        let wz = product(self.w, nz) as f64;
        let (px, py, pz) = (point.x as f64, point.y as f64, point.z as f64);
        v3(
            ((1.0 - (yy + zz)) * px + (xy - wz) * py + (xz + wy) * pz) as f32,
            ((xy + wz) * px + (1.0 - (xx + zz)) * py + (yz - wx) * pz) as f32,
            ((xz - wy) * px + (yz + wx) * py + (1.0 - (xx + yy)) * pz) as f32,
        )
    }

    /// `Quaternion.Inverse` for a unit quaternion — the conjugate. Every rotation the placement
    /// stages carry is unit, so the norm division the general form needs is a no-op here.
    pub(crate) fn inverse(self) -> Quat {
        quat(-self.x, -self.y, -self.z, self.w)
    }

    fn wide(self) -> (f64, f64, f64, f64) {
        (self.x as f64, self.y as f64, self.z as f64, self.w as f64)
    }
}

/// `Quaternion.Dot`.
pub(crate) fn dot(a: Quat, b: Quat) -> f32 {
    a.x * b.x + a.y * b.y + a.z * b.z + a.w * b.w
}

/// `Quaternion.Angle(a, b)`, in degrees.
///
/// `IsEqualUsingDot` is `dot > 0.999999f`, so near-identical rotations return an exact `0` rather
/// than the `acos`'s noise — a cutoff, not a tolerance, and the one that decides the `Rotation` gate
/// in `GenerateDungeonGrid`'s link search. `Rad2Deg` is inlined as the literal `57.29578f`.
///
/// Narrowing follows `unity::angle_of_cosine`: `Mathf.Acos` is `(float)Math.Acos(double)`, so it
/// rounds before the two multiplies, which then round once at the return.
pub(crate) fn angle(a: Quat, b: Quat) -> f32 {
    let num = crate::unity::min(dot(a, b).abs(), 1.0);
    if num > 0.999999 {
        return 0.0;
    }
    let radians = (num as f64).acos() as f32;
    (radians as f64 * 2.0 * crate::unity::RAD_2_DEG as f64) as f32
}

/// The rotation a `TerrainModifier` or `TerrainPlacement` is handed.
///
/// ```csharp
/// // World.AddPrefab
/// rotation = Quaternion.Euler(rotation.eulerAngles);   // a plain Quaternion — no Transform here
/// SpawnPrefab(category, prefab, position, rotation, scale);
/// // World.SpawnPrefab
/// prefab.ApplyTerrainPlacements(position, rotation, scale);
/// prefab.ApplyTerrainModifiers(position, rotation, scale);
/// GameObject instance = prefab.Spawn(position, rotation, scale);   // the normalise is HERE
/// ```
///
/// **Whose job this is** (per the decompiled `World`): the round trip happens exactly once, in
/// `AddPrefab`, before either apply. So it belongs to whichever caller holds a *pre*-`AddPrefab`
/// rotation — a `prefabs.json` or `landmarks.json` one — and must NOT be applied by a caller holding
/// a post-`SpawnPrefab` one, which is what `world.json`'s `spawnTimings` and
/// `placement-matrices.json` record. `terrainmodifier::apply_all` therefore does not do it and the
/// call site does; doing it inside `apply_all` double-trips the captured-transform callers. See
/// `stages/monument_terrain.rs`.
///
/// The Euler round trip only — **not** followed by the transform normalise, which happens one step
/// later in `prefab.Spawn`; folding the normalise in is measurably wrong.
pub(crate) fn add_prefab_euler_round_trip(q: Quat) -> Quat {
    let e = q.euler_angles();
    Quat::euler(e.x, e.y, e.z)
}

/// `static Quaternion rot90 = Quaternion.Euler(0f, 90f, 0f)` — PathList, PathMeshTemplate,
/// GenerateRiverLayout, the rail stages and PlaceDecorRoadside each declare one. Every use is
/// managed `rot90 * v`, so apply it with [`Quat::rotate`], never a per-op f32 product.
pub(crate) fn rot90() -> Quat {
    Quat::euler(0.0, std::hint::black_box(90.0), 0.0)
}

/// `Quaternion.AngleAxis` — icall 2406, `Internal_AngleAxis_Injected` at VA `0x1800b6f20`,
/// transcribed from the disassembly rather than from the usual half-angle formula.
///
/// Three things only the machine code says. The degrees-to-radians conversion is spelled
/// `((angle / 360f) + (angle / 360f)) * 3.1415927f * 0.5f`, in that association, not `angle *
/// Deg2Rad * 0.5f`. The axis is normalised by **dividing** `sinf(half)` by the magnitude once and
/// scaling the three components by the quotient, rather than normalising the axis first. And the
/// degenerate test is `mag <= 1e-6` on the magnitude — not on its square — returning identity.
///
/// `sinf`/`cosf` are the player's statically linked CRT; as in [`euler_to_quaternion`] this maps to
/// Rust's `f32` intrinsics, which is the same UCRT entry point on windows-msvc.
///
/// The half angle is `black_box`ed because every caller in the corpus passes a literal `180f`, and
/// LLVM would otherwise fold the trig in double precision and never reach libm at all.
pub(crate) fn angle_axis(degrees: f32, axis: Vec3) -> Quat {
    let magnitude = ((axis.x * axis.x + axis.y * axis.y) + axis.z * axis.z).sqrt();
    if magnitude <= 1e-6 {
        return IDENTITY;
    }
    let turns = degrees / 360.0;
    let half = std::hint::black_box((turns + turns) * std::f32::consts::PI * 0.5);
    let scale = half.sin() / magnitude;
    quat(scale * axis.x, scale * axis.y, scale * axis.z, half.cos())
}

/// `Vector3.Scale` — elementwise, and each product is a store into a `float` field.
pub(crate) fn scale(a: Vec3, b: Vec3) -> Vec3 {
    v3(a.x * b.x, a.y * b.y, a.z * b.z)
}
