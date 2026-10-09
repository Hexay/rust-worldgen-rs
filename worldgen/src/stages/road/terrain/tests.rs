use super::*;
use crate::stagekit::path::get_depth;
use crate::math::mathx::float2short_mono as float2short;
use crate::unity::smooth_step;

/// `Mathf.SmoothStep(from, to, 0/1)` is exactly `from`/`to` — the carve leans on that for cells
/// outside the fade, which must be left byte-identical rather than merely close.
#[test]
fn smooth_step_pins_its_ends() {
    assert_eq!(smooth_step(0.25, -0.75, 0.0), 0.25);
    assert_eq!(smooth_step(0.25, -0.75, 1.0), -0.75);
    assert_eq!(smooth_step(0.0, 1.0, 0.5), 0.5);
}

/// The clamp is on `t`, not on the result: an out-of-range `t` must not extrapolate.
#[test]
fn smooth_step_clamps_t() {
    assert_eq!(smooth_step(2.0, 5.0, -3.0), 2.0);
    assert_eq!(smooth_step(2.0, 5.0, 4.0), 5.0);
}

/// Mono keeps `f * 32766f + 0.5f` wide to the `(short)` cast; Burst fuses it. The two disagree
/// where the f32-rounded product lands the far side of a half-step, so the stage must not reach
/// for `mathx::float2short`.
#[test]
fn float2short_is_the_mono_spelling_not_the_burst_one() {
    for raw in [0.0f32, 1.0, 0.5, 3.0517578e-5, 0.123456789] {
        assert_eq!(float2short(raw), (raw as f64 * 32766.0 + 0.5) as i32 as i16);
    }
    // Round-trip through the quantisation the carve writes and reads back.
    for step in 0..64i16 {
        let value = crate::math::mathx::short2float(step * 401);
        assert_eq!(float2short(value), step * 401);
    }
}

/// `GetDepth` rides `SimplexUnsigned`, which spans [0.5, 1.5] — but `Mathf.Lerp` clamps, so the
/// top half of that range saturates at `base * randomScale` instead of extrapolating past it.
/// Spelling it `lerp_unclamped` would deepen every crest of the noise.
#[test]
fn get_depth_clamps_rather_than_extrapolating() {
    assert_eq!(get_depth(0.0, -0.125, 0.75, false, &|_| 1.5), -0.125 * 0.75);
    assert_eq!(get_depth(0.0, -0.125, 0.75, false, &|_| 0.0), -0.125);
    let middle = get_depth(0.0, -0.125, 0.75, false, &|_| 0.5);
    assert!(middle < -0.125 * 0.75 && middle > -0.125);
}

#[test]
fn xz3d_drops_y_rather_than_projecting() {
    assert_eq!(v3(3.0, 7.0, -2.0).xz3d(), v3(3.0, 0.0, -2.0));
}
