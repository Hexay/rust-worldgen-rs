//! `Unity.Mathematics` and `BitUtility` semantics, exactly.
//!
//! These are not conveniences — the details are load-bearing. `math.min(x, y)` returns `x` when
//! `y` is NaN, which the erosion flux step relies on (`min(1, 0/0)` must be 1, not NaN), and
//! `math.normalize` multiplies by a reciprocal square root rather than dividing.

/// `math.min(float, float)`.
pub(crate) fn fmin(x: f32, y: f32) -> f32 {
    if y.is_nan() || x < y {
        x
    } else {
        y
    }
}

/// `math.max(float, float)`.
pub(crate) fn fmax(x: f32, y: f32) -> f32 {
    if y.is_nan() || x > y {
        x
    } else {
        y
    }
}

pub(crate) fn clamp(x: f32, lo: f32, hi: f32) -> f32 {
    fmax(lo, fmin(hi, x))
}

pub(crate) fn saturate(x: f32) -> f32 {
    clamp(x, 0.0, 1.0)
}

pub(crate) fn unlerp(a: f32, b: f32, x: f32) -> f32 {
    (x - a) / (b - a)
}

pub(crate) fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = saturate((x - a) / (b - a));
    t * t * (3.0 - 2.0 * t)
}

/// Flush-to-zero, keeping the sign. Burst compiles with denormals disabled, so an intermediate that
/// underflows becomes +-0 there while IEEE arithmetic keeps a denormal. Rarely reached, but a
/// denormal that later gets multiplied up stops being invisible.
pub(crate) fn ftz(x: f32) -> f32 {
    if x.abs() < f32::MIN_POSITIVE {
        if x.is_sign_negative() {
            -0.0
        } else {
            0.0
        }
    } else {
        x
    }
}

/// `math.rsqrt` — `1/sqrt(x)`, not a hardware approximation.
pub(crate) fn rsqrt(x: f32) -> f32 {
    1.0 / x.sqrt()
}

pub(crate) fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(crate) fn normalize3(v: [f32; 3]) -> [f32; 3] {
    let scale = rsqrt(dot3(v, v));
    [v[0] * scale, v[1] * scale, v[2] * scale]
}

pub(crate) fn length2(v: [f32; 2]) -> f32 {
    (v[0] * v[0] + v[1] * v[1]).sqrt()
}

pub(crate) fn csum4(v: [f32; 4]) -> f32 {
    v[0] + v[1] + v[2] + v[3]
}

/// How `sin`/`acos` are evaluated.
///
/// `Unity.Mathematics` casts through `System.Math` (f64), but `FloatMode.Deterministic` makes Burst
/// substitute its own library so results do not vary by machine, and that library differs from
/// libm by an ulp on a large share of erosion's arguments. `Burst` is therefore the default;
/// the libm variants are kept because they are what the C# source literally says.
///
/// `Burst` is confirmed correct by disassembly of `lib_burst_generated.dll`: the polynomials are
/// unfused and `acos` is SLEEF's `xacosf`, so `BurstFused` and `BurstAsin` are not what shipped.
/// See docs/spec/NATIVE-READING.md "Burst's trig".
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Trig {
    Double,
    Single,
    Burst,
    BurstFused,
    /// SLEEF `sin`, but `acos` as `pi/2 - asinf(x)`. Both match every sample in the fixture and
    /// disagree on 0.37% of the domain. **Ruled out**: the shipped code is `xacosf` — near/far
    /// branch, `mulsign` pair, `pi` fixup. Kept only to re-measure that 0.37%.
    BurstAsin,
}

impl Trig {
    pub(crate) fn sin(self, x: f32) -> f32 {
        match self {
            Trig::Double => (x as f64).sin() as f32,
            Trig::Single => x.sin(),
            Trig::Burst | Trig::BurstAsin => sin_sleef(x, false),
            Trig::BurstFused => sin_sleef(x, true),
        }
    }

    pub(crate) fn acos(self, x: f32) -> f32 {
        match self {
            Trig::Double => (x as f64).acos() as f32,
            Trig::Single => x.acos(),
            Trig::Burst | Trig::BurstFused => acos_sleef(x),
            Trig::BurstAsin => std::f32::consts::FRAC_PI_2 - x.asin(),
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "double" => Some(Trig::Double),
            "single" => Some(Trig::Single),
            "burst" => Some(Trig::Burst),
            "burst-fused" => Some(Trig::BurstFused),
            "burst-asin" => Some(Trig::BurstAsin),
            _ => None,
        }
    }
}

/// SLEEF's `xacosf` (the 3.5-ulp variant), transcribed from `src/libm/sleefsimdsp.c`.
///
/// Association matters and is kept as written: `u * (x2 * x)`, not `(u * x) * x2`. The `vmla` chain
/// is expanded unfused, which is what the fixture measures — see [`Trig`].
fn acos_sleef(d: f32) -> f32 {
    let a = d.abs();
    let near = a < 0.5;
    let x2 = if near { d * d } else { (1.0 - a) * 0.5 };
    let mut x = if near { a } else { x2.sqrt() };
    if a == 1.0 {
        x = 0.0;
    }

    let mut u = 0.4197454825e-1f32;
    u = u * x2 + 0.2424046025e-1;
    u = u * x2 + 0.4547423869e-1;
    u = u * x2 + 0.7495029271e-1;
    u = u * x2 + 0.1666677296e+0;
    u *= x2 * x;

    let y = std::f32::consts::FRAC_PI_2 - (mulsign(x, d) + mulsign(u, d));
    x += u;
    let r = if near { y } else { x * 2.0 };

    if !near && d < 0.0 {
        3.1415927410125732422 - r
    } else {
        r
    }
}

/// SLEEF's `sinf_u10` primary range, the counterpart to [`acos_sleef`].
///
/// Only the primary range is implemented: erosion calls `sin` on a slope angle in `[0, pi/2]`, so
/// the Payne-Hanek path for huge arguments is unreachable. `fused` is settled — the shipped code is
/// unfused, see docs/spec/NATIVE-READING.md "Burst's trig".
///
/// TODO: these four constants are SLEEF's `PI_A/B/C/D` (large-range split); the shipped code uses
/// the three-term `PI_A2f/B2f/C2f` fast path for `|d| <= 125`. Harmless on `[0, pi/2]` because
/// `q` is 0 there and every term is multiplied away — wrong for any argument that makes `q` non-zero.
fn sin_sleef(d: f32, fused: bool) -> f32 {
    const PI_A2: f32 = 3.140625;
    const PI_B2: f32 = 0.0009670257568359375;
    const PI_C2: f32 = 6.2771141529083251953e-07;
    const PI_D2: f32 = 1.2154201256553420762e-10;

    let mla = |x: f32, y: f32, z: f32| if fused { x.mul_add(y, z) } else { x * y + z };

    let q = (d * std::f32::consts::FRAC_1_PI).round_ties_even();
    let mut x = mla(q, -PI_A2, d);
    x = mla(q, -PI_B2, x);
    x = mla(q, -PI_C2, x);
    x = mla(q, -PI_D2, x);

    let s = x * x;
    if (q as i32) & 1 != 0 {
        x = -x;
    }

    let mut u = 2.6083159809786593541503e-06f32;
    u = mla(u, s, -0.0001981069071916863322258);
    u = mla(u, s, 0.00833307858556509017944336);
    u = mla(u, s, -0.166666597127914428710938);
    mla(s, u * x, x)
}

fn mulsign(x: f32, sign: f32) -> f32 {
    if sign < 0.0 {
        -x
    } else {
        x
    }
}

/// C#'s `(int)someFloat` as Burst compiles it on x64: `cvttss2si`, which truncates toward zero and
/// returns `int.MinValue` — the "integer indefinite" — for NaN and for anything outside `i32`.
///
/// Rust's `as i32` saturates instead, so the two differ for large positive arguments. Whether that
/// can be reached is a question about the data; `crate::runtime::domain` is how it gets measured.
pub(crate) fn float2int(value: f32) -> i32 {
    if value >= -2147483648.0 && value < 2147483648.0 {
        value as i32
    } else {
        i32::MIN
    }
}

const SHORT_2_FLOAT: f32 = 3.051944E-05;
pub(crate) const FLOAT_2_SHORT: f32 = 32766.0;

pub(crate) fn short2float(value: i16) -> f32 {
    value as f32 * SHORT_2_FLOAT
}

/// `BitUtility.Float2Short`. Two details:
///
/// - `mul_add`, not `* +`: Burst fuses this into a single FMA (the AOT library is full of
///   `vfmadd`), so the `value * 32766` intermediate is never rounded. Rounding it twice moved
///   ~100 of 16.8M cells by one quantisation step at size 4500.
/// - The C# `(short)` cast truncates toward zero and keeps the low 16 bits, which is
///   `as i32 as i16`; a direct `as i16` would saturate instead.
pub(crate) fn float2short(value: f32) -> i16 {
    value.mul_add(FLOAT_2_SHORT, 0.5) as i32 as i16
}

/// The same `BitUtility.Float2Short`, compiled by **Mono** rather than Burst.
///
/// `task decomp:regime -- BitUtility.Float2Short` finds eight call sites and **two regimes**: one
/// Burst (`CopyBackFloatHeightToShortHeightJob`, `FloatMode.Deterministic`) and seven Mono, among
/// them `TerrainHeightMap.SetHeight` and `TerrainWaterMap.SetHeight` — the stores
/// `ProcessProceduralObjects` reaches. A method called from both has two correct transcriptions and
/// [`float2short`] was only ever the first.
///
/// `(short)(f * 32766f + 0.5f)` is one expression with no float local in it, so Mono evaluates it in
/// `double` and narrows once — at the `(short)`, which truncates. The product is exact there: an f32
/// mantissa times 32766 needs 39 bits and `double` has 53. Burst instead fuses to a single `f32`
/// result, and **rounding to `f32` can only carry the value UP onto an integer it sat just below**,
/// where truncation then gains one step. That asymmetry is the signature: every such miss is `+1`.
pub(crate) fn float2short_mono(value: f32) -> i16 {
    (value as f64 * FLOAT_2_SHORT as f64 + 0.5) as i32 as i16
}

#[cfg(test)]
mod tests;
