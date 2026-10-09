use super::*;

/// Shaped like the real data: the step keyframe carries infinite tangents while its neighbours
/// carry zero ones, so only one side of each segment is infinite.
fn step(time: f32, value: f32) -> Key {
    Key { time, value, in_tangent: f32::INFINITY, out_tangent: f32::INFINITY }
}

fn flat(time: f32, value: f32) -> Key {
    Key { time, value, in_tangent: 0.0, out_tangent: 0.0 }
}

/// The canyon curve: at size 4500 it is still on its first keyframe, so the multiplier is 0.5 and `TargetCount 2` caps the stage at **one** monument.
#[test]
fn the_canyon_curve_halves_below_its_threshold() {
    let keys = [flat(1000.0, 0.5), step(5000.0, 1.0), flat(6000.0, 1.0)];
    assert_eq!(evaluate(&keys, 4500.0), 0.5);
    assert_eq!(evaluate(&keys, 5000.0), 1.0);
    assert_eq!(evaluate(&keys, 6000.0), 1.0);
}

/// The jungle curve steps at 4500 instead, so the same world size gives a different multiplier —
/// which is why this cannot be hardcoded per stage.
#[test]
fn the_jungle_curve_steps_at_4500() {
    let keys = [flat(1000.0, 0.5), step(4500.0, 1.0), flat(6000.0, 1.0)];
    assert_eq!(evaluate(&keys, 4499.0), 0.5);
    assert_eq!(evaluate(&keys, 4500.0), 1.0);
}

#[test]
fn below_the_first_keyframe_clamps_to_it() {
    let keys = [flat(1000.0, 0.5), step(5000.0, 1.0)];
    assert_eq!(evaluate(&keys, 0.0), 0.5);
    assert_eq!(evaluate(&[], 4500.0), 0.0);
}

#[test]
fn infinite_tangents_and_equal_values_are_both_steps() {
    assert!(is_step(&[flat(1000.0, 0.5), step(5000.0, 1.0), flat(6000.0, 1.0)]));
    assert!(is_step(&[flat(0.0, 1.0), flat(100.0, 1.0)]));
    assert!(is_step(&[]));
}

/// The tripwire. A finite non-zero tangent between different values is a real Hermite segment, and
/// `evaluate` would silently return the left value instead of interpolating.
#[test]
fn a_finite_tangent_between_different_values_is_not_a_step() {
    let keys = [flat(1000.0, 0.5), Key { time: 5000.0, value: 1.0, in_tangent: 0.25, out_tangent: 0.0 }];
    assert!(!is_step(&keys));
}

/// The probe has to write the infinities as strings, and a parser that dropped them would read the
/// tangents as 0 — turning a genuine step curve into "two different values, zero tangents", which
/// `is_step` rejects. So a regression here trips the tripwire rather than passing silently.
#[test]
fn infinity_survives_the_json_round_trip() {
    let parsed = crate::formats::json::parse(
        r#"[{"time":5000.0,"value":1.0,"inTangent":"Infinity","outTangent":"-Infinity"}]"#,
    )
    .unwrap();
    let keys = read(Some(&parsed));
    assert_eq!(keys[0].in_tangent, f32::INFINITY);
    assert_eq!(keys[0].out_tangent, f32::NEG_INFINITY);
}
