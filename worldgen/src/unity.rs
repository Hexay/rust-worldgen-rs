//! `UnityEngine` semantics, exactly — the counterpart to [`crate::math::mathx`], which covers
//! `Unity.Mathematics`.
//!
//! The two are not interchangeable, and the difference is not just which library `sin` comes from.
//! Erosion runs as Burst AOT code and is genuinely 32-bit throughout. The layout stages are plain
//! Mono IL, and **Mono evaluates their float expressions at double precision**, narrowing only
//! where the CLI forces it: a method return typed `float`, a store into a `float` field, or an
//! argument passed to a `float` parameter. C# permits this explicitly ("operations may be
//! performed at higher precision than the result type") and Mono takes it.
//!
//! It is not cosmetic — see docs/spec/PORT-SPEC.md §6 step 3. So every scalar below computes in
//! `f64` and narrows once, at the point the C# does.
//!
//! `Vec3`/`Vec2` fields stay `f32` because `Vector3`'s fields are `float`: constructing one is a
//! narrowing point, which is why the elementwise operators are plain f32.

pub mod gjk;
pub(crate) mod lookrotation;
pub(crate) mod lossyscale;
pub(crate) mod matrix;
pub(crate) mod obb;
pub mod physx;
pub mod quat;
pub mod slerp;

mod angle;
mod mathf;
mod ops;
mod vec2;

use angle::angle_of_cosine;
#[cfg(test)]
use angle::{from_ordered, ordered};

pub(crate) use angle::angle_threshold;
pub use mathf::{clamp, sqrt};
pub(crate) use mathf::{
    ceil_to_int, clamp01, clamp_int, closest_point_on_line, cos, distance_2d, inverse_lerp, lerp,
    lerp_unclamped, max, min, repeat, round_to_int, sin, smooth_step,
};

pub(crate) const EPSILON: f32 = 1E-05;
pub(crate) const RAD_2_DEG: f32 = 57.29578;
pub(crate) const DEG_2_RAD: f32 = std::f32::consts::PI / 180.0;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec2 {
    pub x: f32,
    pub y: f32,
}

pub(crate) const UP: Vec3 = Vec3 { x: 0.0, y: 1.0, z: 0.0 };

pub fn v3(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3 { x, y, z }
}

pub(crate) fn v2(x: f32, y: f32) -> Vec2 {
    Vec2 { x, y }
}

impl Vec3 {
    fn wide(self) -> (f64, f64, f64) {
        (self.x as f64, self.y as f64, self.z as f64)
    }

    /// `Vector3.sqrMagnitude` — a property returning `float`, so it narrows.
    pub(crate) fn sqr_magnitude(self) -> f32 {
        let (x, y, z) = self.wide();
        (x * x + y * y + z * z) as f32
    }

    pub fn magnitude(self) -> f32 {
        let (x, y, z) = self.wide();
        (x * x + y * y + z * z).sqrt() as f32
    }

    /// `Vector3.normalized` — zero, not NaN, below `kEpsilon`. The divisor is the narrowed
    /// magnitude, because `Normalize` reads it out of a `float` local first.
    pub(crate) fn normalized(self) -> Vec3 {
        let magnitude = self.magnitude();
        if !(magnitude > EPSILON) {
            return Vec3::default();
        }
        let (x, y, z) = self.wide();
        let magnitude = magnitude as f64;
        v3((x / magnitude) as f32, (y / magnitude) as f32, (z / magnitude) as f32)
    }

    /// `Vector3Ex.SqrMagnitude2D` — the XZ plane only.
    pub(crate) fn sqr_magnitude_2d(self) -> f32 {
        let (x, _, z) = self.wide();
        (x * x + z * z) as f32
    }

    /// `Vector3Ex.MagnitudeXZ` is `Mathf.Sqrt(v.x * v.x + v.z * v.z)`, and `Mathf.Sqrt` takes a
    /// `float` — so unlike `Vector3.magnitude`, whose cast binds to the `Math.Sqrt` call, the sum
    /// here narrows before the root is taken.
    pub(crate) fn magnitude_2d(self) -> f32 {
        sqrt(self.sqr_magnitude_2d())
    }

    /// `Vector3Ex.XZ2D`.
    pub(crate) fn xz2d(self) -> Vec2 {
        v2(self.x, self.z)
    }

    /// `Vector3Ex.XZ3D(Vector3)` — y flattened, not dropped.
    pub(crate) fn xz3d(self) -> Vec3 {
        v3(self.x, 0.0, self.z)
    }

    pub(crate) fn dot(self, other: Vec3) -> f32 {
        let ((ax, ay, az), (bx, by, bz)) = (self.wide(), other.wide());
        (ax * bx + ay * by + az * bz) as f32
    }

    /// `Vector3.Cross` — each component is one wide `a*b - c*d`, narrowed at the store.
    pub(crate) fn cross(self, other: Vec3) -> Vec3 {
        let ((ax, ay, az), (bx, by, bz)) = (self.wide(), other.wide());
        v3((ay * bz - az * by) as f32, (az * bx - ax * bz) as f32, (ax * by - ay * bx) as f32)
    }

    /// `Vector3.Lerp` — `t` clamped, each component `a + (b - a) * t` wide and narrowed once. At
    /// `t == 1` this is not guaranteed to return `other` bit-for-bit. The elementwise
    /// `a + (b - a) * t` on `Vec3` rounds three times and is off by an ulp on resampled path nodes.
    pub(crate) fn lerp(self, other: Vec3, t: f32) -> Vec3 {
        v3(lerp(self.x, other.x, t), lerp(self.y, other.y, t), lerp(self.z, other.z, t))
    }

    /// `Vector3.LerpUnclamped` — [`Vec3::lerp`] without the clamp.
    pub(crate) fn lerp_unclamped(self, other: Vec3, t: f32) -> Vec3 {
        v3(
            lerp_unclamped(self.x, other.x, t),
            lerp_unclamped(self.y, other.y, t),
            lerp_unclamped(self.z, other.z, t),
        )
    }

    pub(crate) fn distance(self, other: Vec3) -> f32 {
        (self - other).magnitude()
    }

    /// `Vector3.Angle`, in degrees. `sqrMagnitude` and `Dot` are separate float-returning members,
    /// so each narrows before the expression that combines them.
    pub(crate) fn angle(self, other: Vec3) -> f32 {
        match self.angle_cosine(other) {
            Some(cosine) => angle_of_cosine(cosine),
            None => 0.0,
        }
    }

    /// `self.angle(other) > degrees`, without the `acos`.
    ///
    /// `threshold` must be [`angle_threshold`] of the same `degrees`. It is a parameter rather than
    /// computed here because the bisection behind it costs ~30 `acos` calls and belongs outside the
    /// caller's loop — which is the entire point of the exercise.
    pub(crate) fn angle_exceeds(self, other: Vec3, threshold: f32, degrees: f32) -> bool {
        match self.angle_cosine(other) {
            Some(cosine) => cosine < threshold,
            // The degenerate branch makes `angle` return 0, so the comparison is against 0.
            None => 0.0 > degrees,
        }
    }

    /// The clamped cosine [`Vec3::angle`] hands to `acos`, or `None` where it takes the degenerate
    /// branch and returns 0 outright. Split out so a caller can compare angles without computing
    /// one — see [`angle_threshold`].
    pub(crate) fn angle_cosine(self, other: Vec3) -> Option<f32> {
        let denominator =
            ((self.sqr_magnitude() as f64) * (other.sqr_magnitude() as f64)).sqrt() as f32;
        if denominator < 1E-15 {
            return None;
        }
        Some(clamp((self.dot(other) as f64 / denominator as f64) as f32, -1.0, 1.0))
    }
}

/// `Vector3.Cross` in native C++ / Burst code — true f32, unlike [`Vec3::cross`].
pub(crate) fn cross_f32(a: Vec3, b: Vec3) -> Vec3 {
    v3(a.y * b.z - a.z * b.y, a.z * b.x - a.x * b.z, a.x * b.y - a.y * b.x)
}

/// `Vector3.Dot` in native C++ / Burst code — true f32, `(x*x' + y*y') + z*z'`, unlike [`Vec3::dot`].
pub(crate) fn dot_f32(a: Vec3, b: Vec3) -> f32 {
    a.x * b.x + a.y * b.y + a.z * b.z
}

#[cfg(test)]
mod tests;
