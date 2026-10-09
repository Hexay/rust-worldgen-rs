use crate::unity::{v3, Vec3};

use super::Quat;

impl Quat {
    /// `Quaternion.eulerAngles`, transcribed from `QuaternionScripting::ToEuler` at `order = 4`.
    ///
    /// ```csharp
    /// get { return Internal_MakePositive(Internal_ToEulerRad(in this) * 57.29578f); }
    /// ```
    ///
    /// **Addresses are for the dedicated server's `UnityPlayer.dll`** (steamcmd's `rust_dedicated`), which is the build the port targets. The client install is a *different*
    /// binary with the same icall index but different function addresses. Name index **2404**, cross-checked by neighbours 2403
    /// `Internal_FromEulerRad_Injected` and 2405 `Internal_ToAxisAngleRad`; thunk `0x1800b6e00`,
    /// which normalises through `0x1800575b0` and calls `0x180586080` with `order = 4`.
    ///
    /// `0x180586080` never reads its `order` argument, so it *is* the ZXY specialisation — the
    /// other five orders live in code this has not read. `rsi`/`rdi` there hold two address
    /// constants that are compared and never equal; that is a devirtualised template's dead
    /// compare-against-sentinel, and the branches it guards are unreachable.
    ///
    /// The non-singular arm, with the f32 association the disassembly emits:
    ///
    /// ```text
    /// sin_x = (z*y) - (x*w)                                  ; doubled by self-add
    /// singular when |sin_x| >= 0.4999989867210388            ; 0x3effffde, just under a half
    /// x = -asinf(clamp(2*sin_x, -1, 1))
    /// y =  atan2f(2*((w*y) + (x*z)), (((z*z) - (x*x)) - (y*y)) + (w*w))
    /// z =  atan2f(2*((w*z) + (x*y)), (((y*y) - (z*z)) - (x*x)) + (w*w))
    /// ```
    ///
    /// For a pure yaw this collapses to `y = atan2(2wy, w² - y²)`.
    ///
    /// `atan2f` is the CRT body at `0x181bd1084`, transcribed in [`super::atan2`]; `asinf`
    /// (`0x181bd0a54`) is f32 throughout, transcribed in [`asinf`].
    pub(crate) fn euler_angles(self) -> Vec3 {
        let q = self.normalize_safe();
        let (x, y, z, w) = (q.x, q.y, q.z, q.w);

        let sin_x = z * y - x * w;
        let doubled = sin_x + sin_x;
        let pitch = -asinf(clamp_unit(doubled));

        if sin_x.abs() >= 0.4999989867210388 {
            // Gimbal lock: the yaw absorbs the roll, so roll is zero and yaw comes from the
            // products of the sum and difference pairs rather than from the matrix diagonal.
            let a = z * y + x * w;
            let b = w * z + x * y;
            let c = x * y - w * z;
            let d = x * w - z * y;
            let yaw = atan2f(c * d + a * b, a * d - c * b);
            return degrees(v3(pitch, yaw, 0.0));
        }

        let yaw = {
            let n = w * y + x * z;
            atan2f(n + n, ((z * z - x * x) - y * y) + w * w)
        };
        let roll = {
            let n = w * z + x * y;
            atan2f(n + n, ((y * y - z * z) - x * x) + w * w)
        };
        degrees(v3(pitch, yaw, roll))
    }
}

/// `ToEulerRad(q) * 57.29578f`, then `MakePositive`. The multiply is `Vector3 * float`, which
/// writes float fields, so each component rounds once.
fn degrees(radians: Vec3) -> Vec3 {
    let one = |r: f32| make_positive((r as f64 * 57.29578f32 as f64) as f32);
    v3(one(radians.x), one(radians.y), one(radians.z))
}

use super::atan2::atan2f;

/// The `min(1, v)` / `-1` clamp `0x180586030` applies before `asinf`.
fn clamp_unit(v: f32) -> f32 {
    if -1.0f32 > v {
        -1.0
    } else {
        1.0f32.min(v)
    }
}

/// `asinf` at `0x181bd0a54` in build 287's `UnityPlayer.dll` (`C:\rust-builds\287-24253458`).
///
/// **f32 throughout**, unlike the `atan2f` beside it whose body promotes to double, which is why one
/// of the pair is the port's `f64` spelling and the other could never be. Rust's own `f32::asin` is
/// the UCRT's, a *different* implementation, and is not this function.
///
/// ```text
/// exp = (bits >> 23) & 0xff
/// exp <  0x71  (|x| < 2^-14)   return x                       ; only the inexact flag is raised
/// exp >= 0x7f  (|x| >= 1)      +-pi/2 at exactly +-1, else a domain error
/// m = |x|;  z, s = exp >= 0x7e ? ((1-m)*0.5, sqrt(z)) : (m*m, -)
/// p = (((C34 - z*C1c)*z - C20)*z + C24)*z          ; a degree-4 numerator over a degree-1
/// q = C30 - z*C2c                                  ; denominator — NOT fdlibm's pS/qS shape
/// |x| < 0.5    result = (p/q)*m + m
/// otherwise    head = s & 0xffff0000               ; fdlibm masks 0xfffff000, this masks 16 bits
///              c = (z - head*head) / (head + s)
///              result = pio4_hi - ((s+s)*(p/q) - (pio2_lo - (c+c)) - (pio4_hi - head*2))
/// sign of x restored by xor
/// ```
///
/// Constants read out of `.rdata` at the addresses the RIP-relative operands name;
/// `0x181c83a10`, four bytes below the block, is the ASCII `"asin"` the domain-error report uses,
/// which is the cross-check that this is the right block and not a neighbour's.
///
/// The `|x| > 0.975` shortcut fdlibm has is **absent**, so every `|x| >= 0.5` argument takes the
/// `head` arm, and the split constant is `pio4_hi` rather than `pio2_hi`.
pub(super) fn asinf(x: f32) -> f32 {
    const PIO2_LO: f32 = f32::from_bits(0x33a2_2168);
    const PIO4_HI: f32 = f32::from_bits(0x3f49_0fda);
    const C1C: f32 = f32::from_bits(0x3b81_ce6b);
    const C20: f32 = f32::from_bits(0x3d67_8bdd);
    const C24: f32 = f32::from_bits(0x3e3c_94dc);
    const C2C: f32 = f32::from_bits(0x3f56_1f0d);
    const C30: f32 = f32::from_bits(0x3f8d_6fa5);
    const C34: f32 = f32::from_bits(0xbc5b_3fe1);

    let bits = x.to_bits();
    let exponent = (bits >> 23) & 0xff;
    if exponent < 0x71 {
        return x;
    }
    if exponent >= 0x7f {
        return if x == 1.0 {
            f32::from_bits(0x3fc9_0fdb)
        } else if x == -1.0 {
            f32::from_bits(0xbfc9_0fdb)
        } else {
            f32::NAN
        };
    }

    let magnitude = f32::from_bits(bits & 0x7fff_ffff);
    // `z` is the reduced argument the rational is evaluated at, NOT `s * s` — the whole point of the
    // `head` arm below is that those two differ.
    let (z, root) = if exponent >= 0x7e {
        let z = (1.0f32 - magnitude) * 0.5;
        (z, Some(z.sqrt()))
    } else {
        (magnitude * magnitude, None)
    };
    let rational = ((((C34 - z * C1C) * z - C20) * z + C24) * z) / (C30 - z * C2C);

    let result = match root {
        None => rational * magnitude + magnitude,
        Some(s) => {
            let head = f32::from_bits(s.to_bits() & 0xffff_0000);
            let c = (z - head * head) / (head + s);
            let p = (s + s) * rational - (PIO2_LO - (c + c));
            PIO4_HI - (p - (PIO4_HI - head * 2.0))
        }
    };
    if (bits as i32) < 0 {
        -result
    } else {
        result
    }
}

/// `Quaternion.Internal_MakePositive`, per component — managed C#, transcribed as written. The
/// threshold is a hair *below* zero, so a component at exactly 0 is left alone.
fn make_positive(degrees: f32) -> f32 {
    let low = -0.005729578f32;
    let high = 360.0f32 + low;
    if degrees < low {
        degrees + 360.0
    } else if degrees > high {
        degrees - 360.0
    } else {
        degrees
    }
}
