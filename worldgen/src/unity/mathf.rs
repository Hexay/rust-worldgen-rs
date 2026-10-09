use super::{v3, Vec3};

pub(crate) fn sin(x: f32) -> f32 {
    (x as f64).sin() as f32
}

pub(crate) fn cos(x: f32) -> f32 {
    (x as f64).cos() as f32
}

pub fn sqrt(x: f32) -> f32 {
    (x as f64).sqrt() as f32
}

pub(crate) fn min(a: f32, b: f32) -> f32 {
    if a < b {
        a
    } else {
        b
    }
}

pub(crate) fn max(a: f32, b: f32) -> f32 {
    if a > b {
        a
    } else {
        b
    }
}

pub fn clamp(value: f32, low: f32, high: f32) -> f32 {
    if value < low {
        low
    } else if value > high {
        high
    } else {
        value
    }
}

pub(crate) fn clamp01(value: f32) -> f32 {
    clamp(value, 0.0, 1.0)
}

pub(crate) fn clamp_int(value: i32, low: i32, high: i32) -> i32 {
    value.max(low).min(high)
}

/// `Mathf.Lerp` has no `float` locals, so nothing inside it rounds — the whole expression
/// evaluates wide and narrows once at the return. `Clamp01` does narrow, being a call taking a
/// `float`. See docs/guides/BIT-EXACT-METHOD.md on where Mono narrows.
pub(crate) fn lerp(a: f32, b: f32, t: f32) -> f32 {
    let t = clamp01(t) as f64;
    (a as f64 + (b as f64 - a as f64) * t) as f32
}

pub(crate) fn lerp_unclamped(a: f32, b: f32, t: f32) -> f32 {
    (a as f64 + (b as f64 - a as f64) * t as f64) as f32
}

/// The quotient narrows before `Clamp01`, which takes a `float` parameter.
pub(crate) fn inverse_lerp(a: f32, b: f32, value: f32) -> f32 {
    if a == b {
        return 0.0;
    }
    let (a, b, value) = (a as f64, b as f64, value as f64);
    clamp01(((value - a) / (b - a)) as f32)
}

/// `Mathf.SmoothStep`. Both assignments to `t` are stores to a `float` local, so the cubic rounds
/// before it is used; only the returned blend stays wide.
pub(crate) fn smooth_step(from: f32, to: f32, t: f32) -> f32 {
    let t = clamp01(t) as f64;
    let t = (-2.0 * t * t * t + 3.0 * t * t) as f32 as f64;
    ((to as f64) * t + (from as f64) * (1.0 - t)) as f32
}

/// `Mathf.Repeat` is `Clamp(t - Floor(t / length) * length, 0f, length)`; the quotient narrows at
/// `Floor`'s `float` parameter and the difference at `Clamp`'s.
pub(crate) fn repeat(t: f32, length: f32) -> f32 {
    let turns = ((t as f64 / length as f64) as f32).floor();
    clamp((t as f64 - turns as f64 * length as f64) as f32, 0.0, length)
}

/// `Mathf.RoundToInt` is `(int)Math.Round(f)` — banker's rounding, not away-from-zero. The path
/// resampler divides by this, so a tie landing the wrong way changes the node count.
pub(crate) fn round_to_int(value: f32) -> i32 {
    (value as f64).round_ties_even() as i32
}

/// `Mathf.CeilToInt` is `(int)Math.Ceiling(f)` — the ceiling is taken in `double` (the `float`
/// widens at the call), and the `(int)` truncates toward zero. Rust's `as i32` saturates where
/// C#'s cast wraps, which differs only outside `i32`; `PlaceCliffs` feeds it a 2-D distance in
/// metres, so the range is not reachable.
pub(crate) fn ceil_to_int(value: f32) -> i32 {
    (value as f64).ceil() as i32
}

/// `Vector3Ex.Distance2D` — since build 25675327
/// `new Vector3(a.x - b.x, 0f, a.z - b.z).Magnitude2D()`, i.e. `MagnitudeXZ`: the sum of squares
/// narrows at `Mathf.Sqrt`'s `float` parameter, where the old `Vector3.Distance` rooted it wide.
pub(crate) fn distance_2d(a: Vec3, b: Vec3) -> f32 {
    v3(a.x - b.x, 0.0, a.z - b.z).magnitude_2d()
}

/// `Line.ClosestPoint` — clamped to the segment, and degenerate below 1 mm.
pub(crate) fn closest_point_on_line(point0: Vec3, point1: Vec3, position: Vec3) -> Vec3 {
    let along = point1 - point0;
    let magnitude = along.magnitude();
    if magnitude < 0.001 {
        return point0;
    }
    let direction = along / magnitude;
    point0 + direction * clamp((position - point0).dot(direction), 0.0, magnitude)
}
