//! `mathx`, eight lanes wide — the vector counterpart to the scalar Unity.Mathematics semantics.
//!
//! # The bit-safety contract
//!
//! Everything here is **lane-parallel**: lane `i` of the output is the scalar function applied to
//! lane `i` of the input, computed with the same operations in the same order. That is what makes
//! vectorising a bit-exact port free — eight cells are eight independent evaluations, and float
//! arithmetic does not care that they share a register.
//!
//! Two things are therefore banned in this module, and must stay banned:
//!
//! - **Horizontal reductions.** `hadd`, `dpps`, or any tree sum reassociates the additions, and
//!   float add is not associative. Where the C# sums a `float4`, sum it in the C#'s order with
//!   ordinary lane-wise adds across four *planes* (see [`load4`]) — never across lanes.
//! - **FMA contraction.** `a * b + c` must stay a `vmulps` and a `vaddps` unless the original
//!   fuses. Rust never contracts on its own (`-ffp-contract=off` is the default and `target-cpu`
//!   does not change it — measured), so this only means: do not reach for `_mm256_fmadd_ps`
//!   because it looks faster. `erosion::Quirks` records which sites Burst actually fused.
//!
//! Two hardware instructions that look like drop-in replacements are **not**, and are deliberately
//! not offered here:
//!
//! - `_mm256_max_ps` / `_mm256_min_ps` return their *second* operand when either input is NaN;
//!   `math.max` / `math.min` return their *first*. The erosion flux step depends on the latter
//!   (`min(1, 0/0)` must be 1). Use [`fmax`] / [`fmin`].
//! - `_mm256_rsqrt_ps` is a 12-bit approximation. `math.rsqrt` is `1 / sqrt(x)` to the last bit.
//!   Use [`rsqrt`].
//!
//! # Safety
//!
//! Every `unsafe fn` here is unsafe only for `#[target_feature(enable = "avx2")]`: call it after
//! [`available`] has returned true.

#![cfg(target_arch = "x86_64")]
#![allow(dead_code, clippy::missing_safety_doc)]

mod sleef;

use std::arch::x86_64::*;

pub(crate) use sleef::{acos_sleef, sin_sleef};

/// Whether the vector paths may run. Every caller needs this: the scalar kernel stays the
/// reference implementation and the fallback, so a machine without AVX2 still produces the
/// same bits, only slower.
pub(crate) fn available() -> bool {
    std::arch::is_x86_feature_detected!("avx2")
}

/// Splits `len` into the 8-wide body and the scalar tail, for the standard
/// `vector body, then finish the remainder scalar` shape:
///
/// ```text
/// let tail = simdx::body8(part.len());
/// for block in (0..tail).step_by(8) { unsafe { vector_kernel(block) } }
/// for i in tail..part.len() { scalar_kernel(i) }
/// ```
pub(crate) fn body8(len: usize) -> usize {
    len - len % 8
}

// ---- Unity.Mathematics scalar semantics, lane-wise ----

/// `math.max(x, y)` = `if y.is_nan() || x > y { x } else { y }`.
///
/// Not `_mm256_max_ps`: that returns `y` when `x` is NaN, this returns `y` only when `x` is not
/// greater and `y` is not NaN.
#[target_feature(enable = "avx2")]
pub(crate) unsafe fn fmax(x: __m256, y: __m256) -> __m256 {
    let take_x = _mm256_or_ps(
        _mm256_cmp_ps(y, y, _CMP_UNORD_Q),
        _mm256_cmp_ps(x, y, _CMP_GT_OQ),
    );
    _mm256_blendv_ps(y, x, take_x)
}

/// `math.min(x, y)` = `if y.is_nan() || x < y { x } else { y }`.
#[target_feature(enable = "avx2")]
pub(crate) unsafe fn fmin(x: __m256, y: __m256) -> __m256 {
    let take_x = _mm256_or_ps(
        _mm256_cmp_ps(y, y, _CMP_UNORD_Q),
        _mm256_cmp_ps(x, y, _CMP_LT_OQ),
    );
    _mm256_blendv_ps(y, x, take_x)
}

/// `math.clamp(x, lo, hi)` = `max(lo, min(hi, x))` — argument order matters for NaN.
#[target_feature(enable = "avx2")]
pub(crate) unsafe fn clamp(x: __m256, lo: __m256, hi: __m256) -> __m256 {
    fmax(lo, fmin(hi, x))
}

#[target_feature(enable = "avx2")]
pub(crate) unsafe fn saturate(x: __m256) -> __m256 {
    clamp(x, _mm256_setzero_ps(), _mm256_set1_ps(1.0))
}

/// `math.smoothstep(a, b, x)`. The `(x - a) / (b - a)` is a real division: `b - a == 10` does not
/// license a multiply by `0.1`, which is not representable.
#[target_feature(enable = "avx2")]
pub(crate) unsafe fn smoothstep(a: __m256, b: __m256, x: __m256) -> __m256 {
    let t = saturate(_mm256_div_ps(_mm256_sub_ps(x, a), _mm256_sub_ps(b, a)));
    _mm256_mul_ps(
        _mm256_mul_ps(t, t),
        _mm256_sub_ps(_mm256_set1_ps(3.0), _mm256_mul_ps(_mm256_set1_ps(2.0), t)),
    )
}

/// `math.rsqrt` — `1 / sqrt(x)`, not `_mm256_rsqrt_ps`'s 12-bit approximation.
#[target_feature(enable = "avx2")]
pub(crate) unsafe fn rsqrt(x: __m256) -> __m256 {
    _mm256_div_ps(_mm256_set1_ps(1.0), _mm256_sqrt_ps(x))
}

/// `math.length(float2)` on separated planes.
#[target_feature(enable = "avx2")]
pub(crate) unsafe fn length2(x: __m256, y: __m256) -> __m256 {
    _mm256_sqrt_ps(_mm256_add_ps(_mm256_mul_ps(x, x), _mm256_mul_ps(y, y)))
}

/// `math.dot(float3, float3)` on separated planes, associated `((p0 + p1) + p2)` as the C# writes
/// it. This is a *vertical* dot across three planes, not a horizontal one across lanes.
#[target_feature(enable = "avx2")]
pub(crate) unsafe fn dot3(a: [__m256; 3], b: [__m256; 3]) -> __m256 {
    _mm256_add_ps(
        _mm256_add_ps(_mm256_mul_ps(a[0], b[0]), _mm256_mul_ps(a[1], b[1])),
        _mm256_mul_ps(a[2], b[2]),
    )
}

/// `math.normalize(float3)` on separated planes.
#[target_feature(enable = "avx2")]
pub(crate) unsafe fn normalize3(v: [__m256; 3]) -> [__m256; 3] {
    let scale = rsqrt(dot3(v, v));
    [
        _mm256_mul_ps(v[0], scale),
        _mm256_mul_ps(v[1], scale),
        _mm256_mul_ps(v[2], scale),
    ]
}

/// Flush-to-zero keeping the sign, matching `mathx::ftz` — Burst compiles with denormals disabled.
#[target_feature(enable = "avx2")]
pub(crate) unsafe fn ftz(x: __m256) -> __m256 {
    let sign = _mm256_set1_ps(-0.0);
    let tiny = _mm256_cmp_ps(
        _mm256_andnot_ps(sign, x),
        _mm256_set1_ps(f32::MIN_POSITIVE),
        _CMP_LT_OQ,
    );
    _mm256_blendv_ps(x, _mm256_and_ps(x, sign), tiny)
}

// ---- AoS to SoA ----
//
// Unity stores `NativeArray<float2>` and `NativeArray<float4>` interleaved, so a kernel that wants
// to work on eight cells at once has to transpose. These are the two layouts that show up.

/// Eight consecutive `float4`s to four planes: `out[k]` holds component `k` of cells `0..8`.
#[target_feature(enable = "avx2")]
pub(crate) unsafe fn load4(src: *const f32) -> [__m256; 4] {
    let lo = transpose4(
        _mm_loadu_ps(src),
        _mm_loadu_ps(src.add(4)),
        _mm_loadu_ps(src.add(8)),
        _mm_loadu_ps(src.add(12)),
    );
    let hi = transpose4(
        _mm_loadu_ps(src.add(16)),
        _mm_loadu_ps(src.add(20)),
        _mm_loadu_ps(src.add(24)),
        _mm_loadu_ps(src.add(28)),
    );
    [
        _mm256_set_m128(hi[0], lo[0]),
        _mm256_set_m128(hi[1], lo[1]),
        _mm256_set_m128(hi[2], lo[2]),
        _mm256_set_m128(hi[3], lo[3]),
    ]
}

/// The inverse of [`load4`].
#[target_feature(enable = "avx2")]
pub(crate) unsafe fn store4(dst: *mut f32, planes: [__m256; 4]) {
    let lo = transpose4(
        _mm256_castps256_ps128(planes[0]),
        _mm256_castps256_ps128(planes[1]),
        _mm256_castps256_ps128(planes[2]),
        _mm256_castps256_ps128(planes[3]),
    );
    let hi = transpose4(
        _mm256_extractf128_ps(planes[0], 1),
        _mm256_extractf128_ps(planes[1], 1),
        _mm256_extractf128_ps(planes[2], 1),
        _mm256_extractf128_ps(planes[3], 1),
    );
    for (i, v) in lo.iter().chain(hi.iter()).enumerate() {
        _mm_storeu_ps(dst.add(i * 4), *v);
    }
}

/// Eight consecutive `float2`s to an `(x, y)` plane pair.
#[target_feature(enable = "avx2")]
pub(crate) unsafe fn load2(src: *const f32) -> (__m256, __m256) {
    let a = _mm256_loadu_ps(src);
    let b = _mm256_loadu_ps(src.add(8));
    (
        halves(_mm256_shuffle_ps(a, b, 0b10_00_10_00)),
        halves(_mm256_shuffle_ps(a, b, 0b11_01_11_01)),
    )
}

/// The inverse of [`load2`].
#[target_feature(enable = "avx2")]
pub(crate) unsafe fn store2(dst: *mut f32, x: __m256, y: __m256) {
    let (px, py) = (halves(x), halves(y));
    _mm256_storeu_ps(dst, _mm256_unpacklo_ps(px, py));
    _mm256_storeu_ps(dst.add(8), _mm256_unpackhi_ps(px, py));
}

/// Swaps the middle two 64-bit halves — its own inverse, which is why [`load2`] and [`store2`]
/// share it.
#[target_feature(enable = "avx2")]
unsafe fn halves(v: __m256) -> __m256 {
    _mm256_castpd_ps(_mm256_permute4x64_pd(_mm256_castps_pd(v), 0b11_01_10_00))
}

#[target_feature(enable = "avx2")]
unsafe fn transpose4(a: __m128, b: __m128, c: __m128, d: __m128) -> [__m128; 4] {
    let t0 = _mm_unpacklo_ps(a, b);
    let t1 = _mm_unpackhi_ps(a, b);
    let t2 = _mm_unpacklo_ps(c, d);
    let t3 = _mm_unpackhi_ps(c, d);
    [
        _mm_movelh_ps(t0, t2),
        _mm_movehl_ps(t2, t0),
        _mm_movelh_ps(t1, t3),
        _mm_movehl_ps(t3, t1),
    ]
}

#[cfg(test)]
mod tests;
