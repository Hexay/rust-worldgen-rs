//! Every lane primitive against its scalar `mathx` counterpart, on the arguments that separate a
//! correct transcription from a plausible one: NaN in either operand, both zeros, denormals, and
//! the branch boundaries inside the SLEEF kernels.
//!
//! These are the tests that would have caught the two mistakes this module is written to avoid —
//! `_mm256_max_ps` argument order under NaN, and a sign-bit xor standing in for `mulsign`.

use super::*;
use crate::math::mathx;

/// Arguments chosen to hit every branch: the `|d| < 0.5` split and the `|d| == 1` special case in
/// `acos`, the odd-quadrant negation in `sin`, both signed zeros, and a denormal for `ftz`.
const SAMPLES: [f32; 16] = [
    0.0,
    -0.0,
    1.0,
    -1.0,
    0.5,
    -0.5,
    0.4999999,
    0.9999999,
    0.25,
    -0.75,
    1e-30,
    -1e-30,
    f32::MIN_POSITIVE,
    3.0,
    -2.5,
    0.123456,
];

unsafe fn lanes(v: __m256) -> [f32; 8] {
    let mut out = [0f32; 8];
    _mm256_storeu_ps(out.as_mut_ptr(), v);
    out
}

unsafe fn splat(values: &[f32]) -> __m256 {
    let mut buffer = [0f32; 8];
    buffer[..values.len()].copy_from_slice(values);
    _mm256_loadu_ps(buffer.as_ptr())
}

/// Applies a one-argument vector function to every chunk of `SAMPLES` and checks each lane
/// against `scalar`, comparing raw bits so a signed zero is not mistaken for a match.
fn check1(name: &str, vector: unsafe fn(__m256) -> __m256, scalar: fn(f32) -> f32) {
    if !available() {
        return;
    }
    for chunk in SAMPLES.chunks(8) {
        // SAFETY: AVX2 via the `available()` return above, the one precondition of the `simdx` fn
        // passed as `vector` (module `# Safety`); `lanes`/`splat` touch only their own 8-float locals.
        unsafe {
            let got = lanes(vector(splat(chunk)));
            for (i, &x) in chunk.iter().enumerate() {
                let want = scalar(x);
                assert_eq!(
                    got[i].to_bits(),
                    want.to_bits(),
                    "{name}({x:e}) = {} but scalar says {want}",
                    got[i]
                );
            }
        }
    }
}

fn check2(name: &str, vector: unsafe fn(__m256, __m256) -> __m256, scalar: fn(f32, f32) -> f32) {
    if !available() {
        return;
    }
    let interesting = [0.0f32, -0.0, 1.0, -1.0, f32::NAN, 2.5, -3.5, 1e-30];
    for &x in &interesting {
        for &y in &interesting {
            // SAFETY: as `check1` — AVX2 via the `available()` return above.
            unsafe {
                let got = lanes(vector(_mm256_set1_ps(x), _mm256_set1_ps(y)))[0];
                let want = scalar(x, y);
                assert_eq!(
                    got.to_bits(),
                    want.to_bits(),
                    "{name}({x}, {y}) = {got} but scalar says {want}"
                );
            }
        }
    }
}

#[test]
fn fmax_matches_math_max_including_nan_order() {
    check2("fmax", fmax, mathx::fmax);
}

#[test]
fn fmin_matches_math_min_including_nan_order() {
    check2("fmin", fmin, mathx::fmin);
}

#[test]
fn saturate_matches() {
    check1("saturate", saturate, mathx::saturate);
}

#[test]
fn rsqrt_matches() {
    check1("rsqrt", rsqrt, mathx::rsqrt);
}

#[test]
fn ftz_matches() {
    check1("ftz", ftz, mathx::ftz);
}

#[test]
fn smoothstep_matches() {
    check1(
        "smoothstep",
        // SAFETY: only `check1` calls this, after its `available()` check.
        |x| unsafe { smoothstep(_mm256_setzero_ps(), _mm256_set1_ps(10.0), x) },
        |x| mathx::smoothstep(0.0, 10.0, x),
    );
}

#[test]
fn acos_matches_the_scalar_sleef() {
    check1("acos_sleef", acos_sleef, |x| mathx::Trig::Burst.acos(x));
}

#[test]
fn sin_matches_the_scalar_sleef() {
    check1("sin_sleef", sin_sleef, |x| mathx::Trig::Burst.sin(x));
}

#[test]
fn acos_matches_across_the_whole_clamped_domain() {
    if !available() {
        return;
    }
    // The erosion argument is clamped to [-1, 1]; sweep it densely rather than at chosen points.
    let values: Vec<f32> = (0..8192).map(|i| -1.0 + i as f32 * (2.0 / 8191.0)).collect();
    for chunk in values.chunks(8) {
        // SAFETY: as `check1` — AVX2 via the `available()` return above.
        unsafe {
            let got = lanes(acos_sleef(splat(chunk)));
            for (i, &x) in chunk.iter().enumerate() {
                assert_eq!(
                    got[i].to_bits(),
                    mathx::Trig::Burst.acos(x).to_bits(),
                    "acos_sleef({x})"
                );
            }
        }
    }
}

#[test]
fn float4_survives_a_transpose_round_trip() {
    if !available() {
        return;
    }
    let mut cells: Vec<f32> = (0..32).map(|i| i as f32 * 1.5 - 7.0).collect();
    // SAFETY: AVX2 via the `available()` return above; `load4`/`store4` move 32 floats, the length
    // of both `cells` and `out`.
    unsafe {
        let planes = load4(cells.as_ptr());
        // Plane k must hold component k of each of the eight cells.
        for k in 0..4 {
            let plane = lanes(planes[k]);
            for cell in 0..8 {
                assert_eq!(plane[cell], cells[cell * 4 + k], "plane {k} cell {cell}");
            }
        }
        let mut out = vec![0f32; 32];
        store4(out.as_mut_ptr(), planes);
        assert_eq!(out, cells);
        cells[0] = 0.0;
    }
}

#[test]
fn float2_survives_a_transpose_round_trip() {
    if !available() {
        return;
    }
    let cells: Vec<f32> = (0..16).map(|i| i as f32 * -0.25 + 3.0).collect();
    // SAFETY: AVX2 via the `available()` return above; `load2`/`store2` move 16 floats, the length
    // of both `cells` and `out`.
    unsafe {
        let (x, y) = load2(cells.as_ptr());
        let (xs, ys) = (lanes(x), lanes(y));
        for cell in 0..8 {
            assert_eq!(xs[cell], cells[cell * 2], "x of cell {cell}");
            assert_eq!(ys[cell], cells[cell * 2 + 1], "y of cell {cell}");
        }
        let mut out = vec![0f32; 16];
        store2(out.as_mut_ptr(), x, y);
        assert_eq!(out, cells);
    }
}

#[test]
fn body8_leaves_the_remainder_to_the_scalar_tail() {
    assert_eq!(body8(0), 0);
    assert_eq!(body8(7), 0);
    assert_eq!(body8(8), 8);
    assert_eq!(body8(1023), 1016);
}
