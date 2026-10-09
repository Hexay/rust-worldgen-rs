//! `Vector3.Slerp`, transcribed from the native code rather than inferred.
//!
//! It is `[FreeFunction("VectorScripting::Slerp")]` — an InternalCall with no IL, so decompiling
//! `UnityEngine.CoreModule.dll` yields nothing.
//!
//! The body is read directly out of `UnityPlayer.dll`. Mono resolves internal calls by
//! name, so the binary carries both the name strings and the function pointers; walking one array
//! to an index and the other to an address lands on `Vector3::Slerp` at `0x18056cca0` in build
//! 286. docs/spec/NATIVE-READING.md has the recipe and the full disassembly.
//!
//! What follows is that disassembly, instruction for instruction. Every add order below is the
//! one the machine code uses, including the two that no reasonable person would guess:
//!
//! - the dot product sums the **y** term first, `(a.y*b.y + a.x*b.x) + a.z*b.z`, and the cross
//!   product's magnitude does the same;
//! - the rotation is a real 3x3 Rodrigues matrix from `AxisAngleToMatrix`, applied with its own
//!   add order — algebraically the orthonormal-basis form, numerically not.
//!
//! **Only the second one can move a bit.** IEEE addition and multiplication are commutative; only
//! association is not. The y-first spellings are kept as a faithful transcription; the thing to
//! check in the disassembly if this ever drifts is a re-*association* — `y + (x + z)` would differ.
//!
//! Everything here is deliberately f32. `unity.rs` widens to double because Mono does that to
//! managed IL; this is native C++, where float arithmetic stays float.
//!
//! The binary does not settle which `sinf`/`cosf`/`acosf` the player linked in, so [`Trig`] stays
//! a knob. [`Trig::Player`] is right: `math/crt.rs` transcribes the player's own `acosf` from
//! `0x181bd0c40`, because Rust's intrinsic and this process's UCRT are a few ulps from Unity's.
//! [`Trig::Wide`] scores worse, which rules out the CRT forwarding its f32 entry points to the
//! double ones.

use crate::unity::{clamp01, cross_f32 as cross, Vec3, EPSILON};

/// `0x3f7fff58` — the parallel cutoff, the C++ compiler's stored constant. Equal to `1.0 - EPSILON`
/// rounded in f32; the test pins that.
const PARALLEL: f32 = f32::from_bits(0x3f7f_ff58);

/// `0x40490fdb` — `float` pi, not `std::f32::consts::PI` narrowed from the double constant.
const PI: f32 = f32::from_bits(0x4049_0fdb);

/// `k1OverSqrt2` in `OrthoNormalVectorFast`, `0x3f3504f3`.
const ONE_OVER_SQRT2: f32 = f32::from_bits(0x3f35_04f3);

/// Which `sinf`/`cosf`/`acosf` the player's CRT provides. The disassembly names the call sites but
/// not the implementations, so this is the only genuine unknown left.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum Trig {
    /// Rust's f32 intrinsics — this process's UCRT.
    Native,
    /// Evaluated in double and narrowed — what a CRT whose f32 entry points forward to the double
    /// ones produces.
    Wide,
    /// The player's own statically linked CRT, transcribed in `math/crt.rs`. Rust's intrinsic lowers to
    /// this process's UCRT, which is a different build and a few ulps away.
    #[default]
    Player,
}

/// One coding of `Slerp`. The shape is settled; see the module doc.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Model {
    pub(crate) trig: Trig,
}

impl Model {
    /// `native` or `wide`, naming the trig implementation.
    pub fn parse(spec: &str) -> Option<Self> {
        let mut model = Model::default();
        for part in spec.split(',').filter(|p| !p.is_empty()) {
            match part {
                "native" => model.trig = Trig::Native,
                "wide" | "wide-trig" => model.trig = Trig::Wide,
                "player" | "crt" => model.trig = Trig::Player,
                _ => return None,
            }
        }
        Some(model)
    }

    pub fn name(&self) -> String {
        format!("{:?}", self.trig).to_lowercase()
    }

    pub(crate) fn slerp(self, from: Vec3, to: Vec3, t: f32) -> Vec3 {
        let t = clamp01(t);

        let from_magnitude = magnitude(from);
        let to_magnitude = magnitude(to);
        if from_magnitude < EPSILON || to_magnitude < EPSILON {
            return lerp_native(from, to, t);
        }

        let dot = cosine(from, to, from_magnitude, to_magnitude);
        if dot > PARALLEL {
            return lerp_native(from, to, t);
        }

        let magnitude_t = (1.0 - t) * from_magnitude + t * to_magnitude;
        let u = Vec3 { x: from.x / from_magnitude, y: from.y / from_magnitude, z: from.z / from_magnitude };

        let (axis, angle) = if dot < -PARALLEL {
            (ortho_normal(u), t * PI)
        } else {
            let c = cross(from, to);
            let scale = magnitude_yfirst(c);
            let axis = Vec3 { x: c.x / scale, y: c.y / scale, z: c.z / scale };
            (axis, self.acos(dot) * t)
        };

        let m = self.axis_angle_to_matrix(axis, angle);
        Vec3 {
            x: ((m[3] * u.y + m[0] * u.x) + m[6] * u.z) * magnitude_t,
            y: ((m[4] * u.y + m[1] * u.x) + m[7] * u.z) * magnitude_t,
            z: ((m[5] * u.y + m[2] * u.x) + m[8] * u.z) * magnitude_t,
        }
    }

    /// `AxisAngleToMatrix` — Rodrigues, column-major, so `Get(row, col)` is `m[row + col * 3]`.
    fn axis_angle_to_matrix(self, axis: Vec3, angle: f32) -> [f32; 9] {
        let (sin, cos) = self.sin_cos(angle);
        let k = 1.0 - cos;

        let (x, y, z) = (axis.x, axis.y, axis.z);
        // Cross terms as the binary forms them: y*x, z*x, z*y.
        let (xx, yx, zx) = (x * x, y * x, z * x);
        let (yy, zy, zz) = (y * y, z * y, z * z);
        let (xs, ys, zs) = (x * sin, y * sin, z * sin);

        [
            k * xx + cos,
            k * yx + zs,
            k * zx - ys,
            k * yx - zs,
            k * yy + cos,
            k * zy + xs,
            k * zx + ys,
            k * zy - xs,
            k * zz + cos,
        ]
    }

    fn acos(self, x: f32) -> f32 {
        match self.trig {
            Trig::Native => x.acos(),
            Trig::Wide => (x as f64).acos() as f32,
            Trig::Player => crate::math::crt::acos(x),
        }
    }

    fn sin_cos(self, angle: f32) -> (f32, f32) {
        match self.trig {
            Trig::Native => (angle.sin(), angle.cos()),
            Trig::Wide => {
                let wide = angle as f64;
                (wide.sin() as f32, wide.cos() as f32)
            }
            Trig::Player => (angle.sin(), angle.cos()),
        }
    }
}

/// `Magnitude` — `((x*x + y*y) + z*z)` under the square root, left to right.
fn magnitude(v: Vec3) -> f32 {
    (v.x * v.x + v.y * v.y + v.z * v.z).sqrt()
}

/// The same, except the y term is added first — which the disassembly does for the cross product's
/// magnitude and not for the input magnitudes. Bit-identical to [`magnitude`] by commutativity (the
/// test asserts it); kept only as a faithful transcription. See the module doc.
fn magnitude_yfirst(v: Vec3) -> f32 {
    ((v.y * v.y + v.x * v.x) + v.z * v.z).sqrt()
}

/// `Dot(from, to) / (toMag * fromMag)`, transcribed in the disassembly's operand order. Neither
/// ordering is numerically load-bearing — see the module doc.
fn cosine(from: Vec3, to: Vec3, from_magnitude: f32, to_magnitude: f32) -> f32 {
    let dot = (from.y * to.y + from.x * to.x) + from.z * to.z;
    dot / (to_magnitude * from_magnitude)
}

/// The degenerate and near-parallel branches both land here. Unity's C++ `Lerp` is the weighted
/// form, unlike its C# `Mathf.Lerp` — and terrain normals hit this path constantly.
fn lerp_native(from: Vec3, to: Vec3, t: f32) -> Vec3 {
    let k = 1.0 - t;
    Vec3 { x: t * to.x + k * from.x, y: t * to.y + k * from.y, z: t * to.z + k * from.z }
}

/// `OrthoNormalVectorFast` — any unit vector perpendicular to `v`. It scales by a reciprocal
/// where `Slerp` itself divides; two codings of "normalise" in adjacent functions, and only the
/// disassembly distinguishes them.
fn ortho_normal(v: Vec3) -> Vec3 {
    if v.z.abs() > ONE_OVER_SQRT2 {
        let k = 1.0 / (v.y * v.y + v.z * v.z).sqrt();
        Vec3 { x: 0.0, y: -v.z * k, z: v.y * k }
    } else {
        let k = 1.0 / (v.x * v.x + v.y * v.y).sqrt();
        Vec3 { x: -v.y * k, y: v.x * k, z: 0.0 }
    }
}

/// `NormalizeSafe`, for callers outside `Slerp` that can be handed a zero vector.
pub(crate) fn narrow_normalize(v: Vec3) -> Vec3 {
    let m = magnitude(v);
    if m > EPSILON {
        Vec3 { x: v.x / m, y: v.y / m, z: v.z / m }
    } else {
        Vec3::default()
    }
}

#[cfg(test)]
mod tests;
