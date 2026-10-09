use super::*;

use crate::math::mathx::float2int;

#[test]
fn the_in_range_bounds_are_the_ones_cvttss2si_accepts() {
    assert!(!undefined_as_i32(0.0));
    assert!(!undefined_as_i32(I32_FLOOR));
    assert!(!undefined_as_i32(2147483520.0)); // the largest f32 below 2^31
    assert!(undefined_as_i32(I32_CEILING));
    assert!(undefined_as_i32(-2147483904.0)); // the first f32 below -2^31
    assert!(undefined_as_i32(f32::NAN));
    assert!(undefined_as_i32(f32::INFINITY));
    assert!(undefined_as_i32(f32::NEG_INFINITY));
}

/// The whole reason `float2int` exists: `as i32` is right in range and wrong outside it.
#[test]
fn saturating_and_truncating_casts_agree_exactly_where_the_domain_says() {
    for value in [0.0f32, -0.0, 1.5, -1.5, 4096.0, -4096.0, 2147483520.0, I32_FLOOR] {
        assert_eq!(float2int(value), value as i32, "{value}");
        assert!(!undefined_as_i32(value));
    }
    for value in [f32::INFINITY, 1e30, I32_CEILING] {
        assert_eq!(float2int(value), i32::MIN, "{value}");
        assert_ne!(float2int(value), value as i32, "{value}");
    }
    // NaN and the negative overflow are undefined but land on the same answer either way, which is
    // why `Domain` counts them apart from `outside`.
    for value in [f32::NAN, f32::NEG_INFINITY, -1e30] {
        assert_eq!(float2int(value), i32::MIN);
        assert_eq!(float2int(value).clamp(0, 1024), (value as i32).clamp(0, 1024));
    }
}

#[test]
fn observe_tracks_extremes_and_classifies_the_undefined_samples() {
    let mut domain = Domain::new("test");
    for value in [3.0f32, -1.0, 7.5, f32::NAN, 1e30] {
        domain.observe(value);
    }
    assert_eq!(domain.count, 5);
    assert_eq!(domain.nan, 1);
    assert_eq!(domain.outside, 1);
    assert_eq!(domain.min, -1.0);
    assert_eq!(domain.max, 1e30);
    assert!(!domain.casts_agree());
}

#[test]
fn merge_is_the_union() {
    let mut a = Domain::new("a");
    a.observe(1.0);
    let mut b = Domain::new("a");
    b.observe(-4.0);
    b.observe(9.0);
    a.merge(&b);
    assert_eq!((a.min, a.max, a.count), (-4.0, 9.0, 3));
    assert!(a.casts_agree());
}
