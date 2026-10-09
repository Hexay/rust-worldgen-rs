use super::*;

/// Designed: |d| = 106 m, where one f32 ulp is 7.6e-6 m. `x*x + z*z` is 11236.000796 wide (root
/// 106.0000038, narrows to 106) but 11236.000977 as a float, so `MagnitudeXZ` lands one ulp above
/// 106 and `PlaceCliffs`'
/// `CeilToInt` scores 107. Control: the pre-25675327 `Vector3.Distance` roots wide and gets 106.
#[test]
fn distance_2d_narrows_the_sum_before_the_root() {
    let (a, b) = (v3(105.9575424194336, 5.0, 3.0), v3(0.0, -2.0, 0.0));
    assert_eq!(distance_2d(a, b), 106.00000762939453);
    assert_eq!(ceil_to_int(distance_2d(a, b)), 107);
    let wide = (v3(a.x, 0.0, a.z) - v3(b.x, 0.0, b.z)).magnitude();
    assert_eq!(wide, 106.0);
    assert_eq!(ceil_to_int(wide), 106);
}

/// The whole point of `angle_threshold` is that it moves no bit. This is the check that says so at
/// the only place it could fail — the boundary — by walking every representable cosine either side
/// of the returned threshold and comparing the cheap test against the `acos` it replaces.
#[test]
fn the_threshold_reproduces_the_acos_at_every_cosine_around_it() {
    for degrees in [0.0f32, 1.0, 30.0, 45.0, 89.5, 90.0, 120.0, 179.0] {
        let threshold = angle_threshold(degrees);
        let key = ordered(threshold);
        for step in -4096i64..=4096 {
            let cosine = from_ordered(key + step);
            // `angle_cosine` clamps, so this is the whole domain either function ever sees. Outside
            // it `acos` is NaN and the equivalence genuinely does not hold — which is why the
            // clamp is asserted separately below rather than assumed here.
            if !(-1.0..=1.0).contains(&cosine) {
                continue;
            }
            assert_eq!(
                angle_of_cosine(cosine) > degrees,
                cosine < threshold,
                "degrees {degrees}, cosine {cosine:e} ({step} ulps from the threshold)"
            );
        }
    }
}

/// And across the whole domain, not just the boundary — a threshold that happened to be right
/// locally but had the comparison inverted would pass the test above on a symmetric window.
#[test]
fn the_threshold_reproduces_the_acos_across_the_domain() {
    const STEPS: i32 = 60_000;
    for degrees in [0.0f32, 30.0, 45.0, 90.0, 150.0] {
        let threshold = angle_threshold(degrees);
        for i in 0..=STEPS {
            let cosine = -1.0 + 2.0 * (i as f32 / STEPS as f32);
            assert_eq!(
                angle_of_cosine(cosine) > degrees,
                cosine < threshold,
                "degrees {degrees}, cosine {cosine}"
            );
        }
    }
}

/// The two cutoffs with no bracket to bisect: nothing can exceed 180 degrees, and everything
/// exceeds a negative one. Both must fall out of the comparison rather than being special-cased at
/// each call site.
#[test]
fn the_out_of_range_cutoffs_saturate() {
    assert_eq!(angle_threshold(180.0), f32::NEG_INFINITY);
    assert!(!(-1.0f32 < angle_threshold(180.0)), "180 degrees: nothing is steeper");

    assert_eq!(angle_threshold(-1.0), f32::INFINITY);
    assert!(1.0f32 < angle_threshold(-1.0), "a negative cutoff: everything is steeper");
}

/// End to end through the vector API, including the degenerate branch where `angle` returns 0
/// outright and the cosine does not exist.
#[test]
fn angle_exceeds_agrees_with_angle() {
    let degrees = 30.0f32;
    let threshold = angle_threshold(degrees);
    let cases = [
        v3(0.0, 1.0, 0.0),
        v3(0.0, -1.0, 0.0),
        v3(1.0, 1.0, 0.0),
        v3(1.0, 0.0, 0.0),
        v3(0.1, 0.99, 0.05),
        v3(0.5, 0.866_025_4, 0.0),
        v3(0.577_35, 0.577_35, 0.577_35),
        // The degenerate one: sqrMagnitude underflows the 1e-15 guard.
        v3(0.0, 0.0, 0.0),
        v3(1e-12, 1e-12, 1e-12),
    ];
    for normal in cases {
        assert_eq!(
            UP.angle_exceeds(normal, threshold, degrees),
            UP.angle(normal) > degrees,
            "normal {normal:?}"
        );
    }
}

/// The precondition the test above leans on: `angle_cosine` never hands out a value the `acos`
/// equivalence does not cover. Without this, skipping `|cosine| > 1` there would be hiding a real
/// gap rather than staying inside a documented domain.
#[test]
fn angle_cosine_is_always_clamped() {
    let cases = [
        v3(0.0, 1.0, 0.0),
        v3(1.0, 0.0, 0.0),
        v3(0.0, -1.0, 0.0),
        v3(1e20, 1e20, 1e20),
        v3(1e-8, 1e-8, 1e-8),
        v3(-3.5, 7.25, 0.125),
    ];
    for normal in cases {
        if let Some(cosine) = UP.angle_cosine(normal) {
            assert!((-1.0..=1.0).contains(&cosine), "normal {normal:?} gave cosine {cosine:e}");
        }
    }
}

/// `ordered` has to be a bijection and order-preserving across the sign change, or the bisection
/// above is searching a space it cannot address.
#[test]
fn the_ordered_key_round_trips_and_sorts() {
    let values = [-1.0f32, -0.5, -f32::MIN_POSITIVE, -0.0, 0.0, f32::MIN_POSITIVE, 0.5, 0.866, 1.0];
    for value in values {
        assert_eq!(from_ordered(ordered(value)).to_bits(), value.to_bits(), "{value:e}");
    }
    for pair in values.windows(2) {
        if pair[0] == pair[1] {
            continue; // -0.0 and 0.0 compare equal but carry different keys, which is fine.
        }
        assert!(ordered(pair[0]) < ordered(pair[1]), "{:e} < {:e}", pair[0], pair[1]);
    }
}
