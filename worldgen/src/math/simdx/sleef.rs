//! SLEEF, as Burst's deterministic-mode library evaluates it.

use std::arch::x86_64::*;

/// SLEEF `xacosf`, the counterpart to `mathx::acos_sleef`.
#[target_feature(enable = "avx2")]
pub(crate) unsafe fn acos_sleef(d: __m256) -> __m256 {
    let zero = _mm256_setzero_ps();
    let one = _mm256_set1_ps(1.0);
    let a = _mm256_andnot_ps(_mm256_set1_ps(-0.0), d);
    let near = _mm256_cmp_ps(a, _mm256_set1_ps(0.5), _CMP_LT_OQ);

    let x2 = _mm256_blendv_ps(
        _mm256_mul_ps(_mm256_sub_ps(one, a), _mm256_set1_ps(0.5)),
        _mm256_mul_ps(d, d),
        near,
    );
    let mut x = _mm256_blendv_ps(_mm256_sqrt_ps(x2), a, near);
    x = _mm256_blendv_ps(x, zero, _mm256_cmp_ps(a, one, _CMP_EQ_OQ));

    let mut u = _mm256_set1_ps(0.4197454825e-1);
    for c in [0.2424046025e-1f32, 0.4547423869e-1, 0.7495029271e-1, 0.1666677296e+0] {
        u = _mm256_add_ps(_mm256_mul_ps(u, x2), _mm256_set1_ps(c));
    }
    u = _mm256_mul_ps(u, _mm256_mul_ps(x2, x));

    // mulsign is a compare, not a sign-bit xor: `d == -0.0` must keep the positive sign.
    let negd = _mm256_cmp_ps(d, zero, _CMP_LT_OQ);
    let ms = |v| _mm256_blendv_ps(v, _mm256_sub_ps(zero, v), negd);
    let y = _mm256_sub_ps(
        _mm256_set1_ps(std::f32::consts::FRAC_PI_2),
        _mm256_add_ps(ms(x), ms(u)),
    );
    let r = _mm256_blendv_ps(
        _mm256_mul_ps(_mm256_add_ps(x, u), _mm256_set1_ps(2.0)),
        y,
        near,
    );
    _mm256_blendv_ps(
        r,
        _mm256_sub_ps(_mm256_set1_ps(3.1415927410125732422), r),
        _mm256_andnot_ps(near, negd),
    )
}

/// SLEEF `sinf_u10`, primary range only, unfused — `mathx::sin_sleef(x, false)`.
///
/// Primary range is enough wherever the argument is an angle from `acos`; a caller outside
/// `[-pi, pi]` needs the Payne-Hanek path, which is not implemented.
#[target_feature(enable = "avx2")]
pub(crate) unsafe fn sin_sleef(d: __m256) -> __m256 {
    const PI_A2: f32 = 3.140625;
    const PI_B2: f32 = 0.0009670257568359375;
    const PI_C2: f32 = 6.2771141529083251953e-07;
    const PI_D2: f32 = 1.2154201256553420762e-10;

    let mla = |x, y, z| _mm256_add_ps(_mm256_mul_ps(x, y), z);
    let q = _mm256_round_ps(
        _mm256_mul_ps(d, _mm256_set1_ps(std::f32::consts::FRAC_1_PI)),
        _MM_FROUND_TO_NEAREST_INT | _MM_FROUND_NO_EXC,
    );
    let mut x = mla(q, _mm256_set1_ps(-PI_A2), d);
    x = mla(q, _mm256_set1_ps(-PI_B2), x);
    x = mla(q, _mm256_set1_ps(-PI_C2), x);
    x = mla(q, _mm256_set1_ps(-PI_D2), x);

    let s = _mm256_mul_ps(x, x);
    let odd = _mm256_castsi256_ps(_mm256_cmpeq_epi32(
        _mm256_and_si256(_mm256_cvttps_epi32(q), _mm256_set1_epi32(1)),
        _mm256_set1_epi32(1),
    ));
    x = _mm256_blendv_ps(x, _mm256_sub_ps(_mm256_setzero_ps(), x), odd);

    let mut u = _mm256_set1_ps(2.6083159809786593541503e-06);
    for c in [
        -0.0001981069071916863322258f32,
        0.00833307858556509017944336,
        -0.166666597127914428710938,
    ] {
        u = mla(u, s, _mm256_set1_ps(c));
    }
    mla(s, _mm256_mul_ps(u, x), x)
}
