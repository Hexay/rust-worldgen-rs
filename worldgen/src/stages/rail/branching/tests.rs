//! Pins the primitives the branch geometry rests on — the ones where a plausible-looking Rust
//! spelling is a different function from the C# it replaces.

use crate::stages::rail::common::{sign, signed_angle, smooth_step};
use crate::unity::{v3, UP};

/// `Mathf.SmoothStep` blends the endpoints, so `SmoothStep(0, 2, t)` is twice the cubic — not the
/// cubic of a rescaled input, which is what `mathx::smoothstep` (Burst's `math.smoothstep`)
/// computes. Rail Branching's splay is `SmoothStep(0, 2, t) * 4`, so the two differ by 2x.
#[test]
fn smooth_step_blends_the_endpoints() {
    assert_eq!(smooth_step(0.0, 1.0, 0.0), 0.0);
    assert_eq!(smooth_step(0.0, 1.0, 1.0), 1.0);
    assert_eq!(smooth_step(0.0, 1.0, 0.5), 0.5);
    assert_eq!(smooth_step(0.0, 2.0, 0.5), 1.0);
    // Clamped, and clamped before the cubic rather than after.
    assert_eq!(smooth_step(0.0, 2.0, 4.0), 2.0);
    assert_eq!(smooth_step(0.0, 2.0, -4.0), 0.0);
}

/// `Mathf.Sign(0)` is +1, which is why the entry/exit sign agreement test is not symmetric about a
/// straight branch.
#[test]
fn sign_of_zero_is_positive() {
    assert_eq!(sign(0.0), 1.0);
    assert_eq!(sign(-0.0), 1.0);
    assert_eq!(sign(-1e-30), -1.0);
}

/// `Vector3.SignedAngle` measures counter-clockwise about `axis` when viewed from `+axis`, and the
/// sign comes from `Mathf.Sign` of the projected cross product — so it never returns -0 for a
/// colinear pair.
#[test]
fn signed_angle_is_unsigned_angle_times_the_cross_sign() {
    let forward = v3(0.0, 0.0, 1.0);
    let right = v3(1.0, 0.0, 0.0);
    assert_eq!(signed_angle(forward, right, UP), 90.0);
    assert_eq!(signed_angle(right, forward, UP), -90.0);
    assert_eq!(signed_angle(forward, forward, UP), 0.0);
}
