use std::hint::black_box;

use super::*;

// Every input here goes through `black_box`: these are float ops on literals, which LLVM constant
// folds at release opt levels, and a folded test asserts about the compiler rather than the code.

#[test]
fn a_positive_value_steps_toward_plus_infinity() {
    let one = black_box(1.0f32);
    assert_eq!(nudge(one, 1), 1.000_000_1);
    assert_eq!(nudge(one, -1), 0.999_999_94);
    assert_eq!(gap(nudge(one, 7), one), 7);
}

#[test]
fn a_negative_value_steps_the_same_direction_in_value() {
    let minus_one = black_box(-1.0f32);
    // +1 ulp on -1.0 moves toward zero, because zero is what lies toward +inf.
    assert_eq!(nudge(minus_one, 1), -0.999_999_94);
    assert_eq!(nudge(minus_one, -1), -1.000_000_1);
    assert!(nudge(minus_one, 1) > minus_one);
    assert!(nudge(minus_one, -1) < minus_one);
    assert_eq!(distance(nudge(minus_one, -4), minus_one), 4);
}

#[test]
fn a_step_that_would_cross_zero_lands_on_zero_and_stops() {
    let smallest = black_box(f32::from_bits(1));
    assert_eq!(nudge(smallest, -1).to_bits(), 0.0f32.to_bits());
    assert_eq!(nudge(-smallest, 1).to_bits(), (-0.0f32).to_bits());
    assert_eq!(nudge(nudge(smallest, -1), -1).to_bits(), 0.0f32.to_bits());
    assert_eq!(nudge(black_box(0.0f32), 5).to_bits(), 0.0f32.to_bits());
    assert_eq!(nudge(black_box(-0.0f32), 5).to_bits(), (-0.0f32).to_bits());
}

#[test]
fn non_finite_values_are_left_alone() {
    assert!(nudge(black_box(f32::INFINITY), -1).is_infinite());
    assert!(nudge(black_box(f32::NAN), 1).is_nan());
}

#[test]
fn a_step_out_and_back_returns_the_original() {
    for value in [1.0f32, -1.0, 4095.5, -4095.5, 1e-30, -1e-30, 6.0e7] {
        let value = black_box(value);
        for n in [1, 2, 17, -3, -64] {
            assert_eq!(nudge(nudge(value, n), -n).to_bits(), value.to_bits(), "{value} by {n}");
        }
    }
}

#[test]
fn distance_is_unsigned_and_saturates_across_signs() {
    let (a, b) = (black_box(1.0f32), black_box(1.000_000_1f32));
    assert_eq!(distance(a, b), 1);
    assert_eq!(distance(b, a), 1);
    assert_eq!(gap(a, b), -1);
    assert_eq!(distance(black_box(-1.0f32), a), u32::MAX);
    assert_eq!(distance(a, black_box(f32::NAN)), u32::MAX);
}

#[test]
fn spacing_is_the_width_of_one_step_and_ignores_the_sign() {
    for value in [1.0f32, 4095.5, 6.0e7] {
        let value = black_box(value);
        assert_eq!(spacing(value), nudge(value, 1) - value);
        assert_eq!(spacing(-value), spacing(value));
    }
}
