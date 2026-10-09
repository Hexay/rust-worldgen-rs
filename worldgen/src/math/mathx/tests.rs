use super::*;

/// The erosion flux step relies on `min(1, 0/0) == 1` — see the module docstring. Note the
/// asymmetry that falls out of the same branch: a NaN on the *left* is not preserved either.
#[test]
fn min_and_max_prefer_the_non_nan_operand() {
    assert_eq!(fmin(1.0, f32::NAN), 1.0);
    assert_eq!(fmax(1.0, f32::NAN), 1.0);
    assert_eq!(fmin(f32::NAN, 1.0), 1.0);
    assert_eq!(fmax(f32::NAN, 1.0), 1.0);
}

#[test]
fn ftz_flushes_denormals_and_keeps_the_sign() {
    // The magnitude of the flux lane actually observed diverging at size 1000.
    assert_eq!(ftz(4e-39), 0.0);
    assert!(ftz(-4e-39).is_sign_negative());
    assert_eq!(ftz(f32::MIN_POSITIVE), f32::MIN_POSITIVE);
}

/// The C# `(short)` cast keeps the low 16 bits. A saturating `as i16` would return 32767.
#[test]
fn float2short_wraps_rather_than_saturating() {
    assert_eq!(float2short(1.5), -16387);
    assert_eq!(float2short_mono(1.5), -16387);
}

/// The two regimes disagree, and only in ONE direction — the fused one is never lower.
///
/// Without a value where they part company, [`float2short_mono`] is indistinguishable from an alias
/// and the whole regime split reads as ceremony. So this searches for a witness rather than asserting
/// one: `0.51173776` is a real normalised height from 12345/1000, and around it are inputs whose
/// exact `f * 32766 + 0.5` sits a hair below an integer, where rounding to `f32` carries it over and
/// truncation then gains a step.
#[test]
fn the_fused_spelling_rounds_up_across_a_boundary_and_the_mono_one_does_not() {
    let (mut differing, mut lower) = (0, 0);
    for bits in (0.51173776f32.to_bits()..).take(20000) {
        let value = f32::from_bits(bits);
        let (fused, mono) = (float2short(value), float2short_mono(value));
        if fused != mono {
            differing += 1;
            if fused < mono {
                lower += 1;
            }
        }
    }
    assert!(differing > 0, "the two spellings never disagreed — one of them is not what it claims");
    assert_eq!(lower, 0, "{lower} of {differing} had the fused spelling LOWER; it can only be higher");
}

/// Fusing changes the intermediate but never the quantised result: a bit-pattern sweep of the whole
/// `[2^-8, 1)` input range finds zero inputs where the two forms disagree on the `i16`, despite the
/// intermediate float differing often. Sampled here to keep the test fast.
///
/// This contradicts the `float2short` docstring and makes `verify::explain`'s fused/plain counters
/// unable to discriminate — see the note in that function.
#[test]
fn fusing_float2short_never_changes_the_quantised_result() {
    let mut intermediates_differ = 0;
    for bits in (0x3b80_0000u32..0x3f80_0000).step_by(577) {
        let v = f32::from_bits(bits);
        let fused = v.mul_add(FLOAT_2_SHORT, 0.5);
        let plain = v * FLOAT_2_SHORT + 0.5;
        assert_eq!(fused as i32 as i16, plain as i32 as i16, "differ at {v} (0x{bits:08x})");
        if fused.to_bits() != plain.to_bits() {
            intermediates_differ += 1;
        }
    }
    assert!(intermediates_differ > 0, "the two forms are indistinguishable even before rounding");
}

/// `math.normalize` scales by a reciprocal square root, which rounds twice; dividing rounds once.
#[test]
fn normalize3_multiplies_by_rsqrt_rather_than_dividing() {
    let v = [0.001f32, -1.9, 0.011];
    let length = dot3(v, v).sqrt();
    assert_ne!(normalize3(v)[0].to_bits(), (v[0] / length).to_bits());
    assert_eq!(normalize3(v)[0].to_bits(), (v[0] * rsqrt(dot3(v, v))).to_bits());
}
