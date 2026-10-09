//! Ulp arithmetic for the diagnostics: stepping a float by whole ulps, and measuring how far apart
//! two floats are in representable steps.
//!
//! None of this is on the ported path. It exists for the blame tables — displacing one intermediate
//! by a few ulps and asking whether the miss becomes a match is how `acos`, `NormalizeX` and the
//! bilinear blend were each pinned down. See docs/guides/BIT-EXACT-METHOD.md.
//!
//! [`nudge`] orders by value, not by magnitude: `nudge(x, 1)` is the next float toward `+inf` for
//! either sign, so a sweep over `-n..=n` sweeps a contiguous run of floats through zero-crossings
//! and sign changes alike. Adding to the raw bits does the opposite for negatives and is the one
//! spelling this module deliberately does not offer.

/// Steps `value` by `n` ulps toward `+inf`, or toward `-inf` for negative `n`.
///
/// Zero and non-finite values are returned unchanged: there is no meaningful direction to step a
/// zero without picking a sign, and a sweep that starts producing denormals out of `0.0` measures
/// nothing. A step large enough to cross zero therefore lands on zero and stops — it does not
/// continue into the other sign.
pub fn nudge(value: f32, n: i32) -> f32 {
    if n == 0 || value == 0.0 || !value.is_finite() {
        return value;
    }
    let bits = value.to_bits() as i32;
    let moved = if value > 0.0 { bits + n } else { bits - n };
    f32::from_bits(moved as u32)
}

/// Signed raw-bit difference, `a - b`. Positive means `a` sits above `b` in bit order.
///
/// Only meaningful when both share a sign — across zero the bit patterns are unrelated — but the
/// callers print it as a divergence signature, where a nonsensically large number is itself the
/// answer. Use [`distance`] when the number has to be trusted as a magnitude.
pub fn gap(a: f32, b: f32) -> i64 {
    a.to_bits() as i64 - b.to_bits() as i64
}

/// How many representable floats separate `a` and `b`. Saturates rather than wrapping, and treats
/// a sign difference or a non-finite operand as maximally far apart — the point is only to separate
/// "rounding" from "structurally wrong".
pub fn distance(a: f32, b: f32) -> u32 {
    if a.is_sign_negative() != b.is_sign_negative() || !a.is_finite() || !b.is_finite() {
        return u32::MAX;
    }
    a.to_bits().abs_diff(b.to_bits())
}

/// Width of one ulp at `value` — the gap to the next float of larger magnitude, not a step count.
/// This is the unit the other three are measured in.
pub(crate) fn spacing(value: f32) -> f32 {
    (f32::from_bits(value.to_bits() + 1) - value).abs()
}

#[cfg(test)]
mod tests;
