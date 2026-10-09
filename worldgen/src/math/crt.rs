//! The C runtime the Unity player statically linked, transcribed from `UnityPlayer.dll`.
//!
//! Rust's `f32::acos` lowers to *this* process's UCRT, which is a different build and differs by a
//! few ulps. That difference is the entire residual in [`crate::unity::slerp`] — a four-ulp displacement
//! of `acos` turns every remaining miss into an exact match — so the player's own version has to
//! be reproduced rather than approximated.
//!
//! `acosf` is at `0x181bd0c40` in build 286; docs/spec/NATIVE-READING.md has the recipe for finding it.
//! The shape is fdlibm's, but the coefficients are not fdlibm's, and the mixing of f32 and f64 is
//! specific enough that only the disassembly settles it: the `|x| < 0.5` and `x <= -0.5` branches
//! finish in double while the `x >= 0.5` branch stays entirely in float.

/// The rational approximation `R(z) = p(z) / q(z)`, shared by all three branches. Degree 4 over
/// degree 1, and not the fdlibm fit.
const P4: f32 = f32::from_bits(0xbc5b_3fe1); // -1.338192914e-2
const P3: f32 = f32::from_bits(0x3b81_ce6b); //  3.961374518e-3
const P2: f32 = f32::from_bits(0x3d67_8bdd); //  5.652986839e-2
const P1: f32 = f32::from_bits(0x3e3c_94dc); //  1.841616035e-1
const Q1: f32 = f32::from_bits(0x3f8d_6fa5); //  1.104969621
const Q0: f32 = f32::from_bits(0x3f56_1f0d); //  8.364112973e-1

const HALF_PI_F: f32 = f32::from_bits(0x3fc9_0fdb);
const PI_F: f32 = f32::from_bits(0x4049_0fdb);
const HALF_PI: f64 = f64::from_bits(0x3ff9_21fb_5444_2d18);
/// The tail of pi/2 that does not fit in [`HALF_PI`].
const HALF_PI_TAIL: f64 = f64::from_bits(0x3c91_a626_3314_5c07);
const PI: f64 = f64::from_bits(0x4009_21fb_5444_2d18);

/// `acosf`, as the player computes it.
pub(crate) fn acos(x: f32) -> f32 {
    let bits = x.to_bits();
    let magnitude = bits & 0x7fff_ffff;
    if magnitude > 0x7f80_0000 {
        return x + x;
    }

    let exponent = (bits >> 23) & 0xff;
    // |x| < 2^-26: pi/2 is already the correctly rounded answer.
    if exponent < 0x65 {
        return HALF_PI_F;
    }
    if exponent >= 0x7f {
        return match x {
            1.0 => 0.0,
            -1.0 => PI_F,
            _ => f32::NAN,
        };
    }

    let magnitude = f32::from_bits(magnitude);
    let near_one = exponent >= 0x7e; // |x| >= 0.5
    let z = if near_one { (1.0 - magnitude) * 0.5 } else { magnitude * magnitude };
    let r = rational(z);

    if !near_one {
        // acos(x) = pi/2 - (x - (pi/2 tail - x*R)), with x*R rounded to f32 before widening.
        let correction = HALF_PI_TAIL - (r * x) as f64;
        return (HALF_PI - (x as f64 - correction)) as f32;
    }

    let s = z.sqrt();
    if (bits as i32) < 0 {
        // acos(x) = pi - 2*((s*R - pi/2 tail) + s).
        let tail = (r * s) as f64 - HALF_PI_TAIL;
        return (PI - (tail + s as f64) * 2.0) as f32;
    }

    // The one branch that never widens. `head` is `s` with its low mantissa bits cleared, so
    // `head*head` is exact and `z - head*head` recovers the part of `s` that rounding dropped.
    let head = f32::from_bits(s.to_bits() & 0xffff_0000);
    let correction = (z - head * head) / (head + s);
    ((s + s) * r + (correction + correction)) + head * 2.0
}

fn rational(z: f32) -> f32 {
    let p = (((P4 - z * P3) * z - P2) * z + P1) * z;
    p / (Q1 - z * Q0)
}

#[cfg(test)]
mod tests;
