//! The three primitives this stage introduced, each one a place where the obvious Rust spelling is
//! a different function from the C# it stands for.

use crate::stagekit::path::PathInterpolator;
use crate::stages::rail::common::smooth_step;
use crate::unity::{inverse_lerp, v3};

/// `GetPointByIndex` wraps on a circular path; `GetPoint(int)`, which `GetTangentByIndex` calls,
/// clamps whether or not the path is circular. Every spur joins the ring, so both are evaluated on
/// a circular path at an index the taper regularly drives negative or past the end.
#[test]
fn the_index_accessors_disagree_on_a_circular_path() {
    let ring = PathInterpolator::new(vec![
        v3(0.0, 0.0, 0.0),
        v3(10.0, 0.0, 0.0),
        v3(10.0, 0.0, 10.0),
        v3(0.0, 0.0, 10.0),
        v3(0.0, 0.0, 0.0),
    ]);
    assert!(ring.circular);
    // A closed ring repeats its first point as its last, so the wrap lands on the duplicate rather
    // than on the corner before it: index -1 is points[4], not points[3].
    assert_eq!(ring.get_point_by_index(-1), ring.points[4]);
    assert_ne!(ring.get_point_by_index(-1), ring.points[3]);
    assert_eq!(ring.get_point_by_index(6), ring.points[1]);
    // The clamping accessor stops at the ends instead of wrapping round to them.
    assert_eq!(ring.get_point_index(-1), ring.points[0]);
    assert_eq!(ring.get_point_index(9), ring.points[4]);
}

#[test]
fn a_straight_path_is_not_circular_and_both_accessors_clamp() {
    let line = PathInterpolator::new(vec![v3(0.0, 0.0, 0.0), v3(100.0, 0.0, 0.0)]);
    assert!(!line.circular);
    assert_eq!(line.get_point_by_index(-4).x, 0.0);
    assert_eq!(line.get_point_by_index(9).x, 100.0);
}

/// `Mathf.SmoothStep` reassigns `t` to the same `float` local, so its cubic rounds to f32 before
/// the blend reads it — a real narrowing, observable for about a quarter of random endpoint pairs.
///
/// It is **not** observable at any call site in this codebase, and this test says so rather than
/// leaving the next reader to assume the transcription earns its keep. Every one is
/// `SmoothStep(0, x, t)` with `x` a power of two: `from` at zero drops the second term, and scaling
/// by a power of two is exact, so rounding the cubic first cannot change the product. The taper
/// evaluates at sevenths, which was the case suspected of breaking, and it agrees there too.
#[test]
fn narrowing_the_cubic_is_faithful_but_changes_no_call_site() {
    let taper = |i: i32| smooth_step(0.0, 2.0, inverse_lerp(7.0, 0.0, i as f32)) * 4.0;
    assert_eq!(taper(0), 8.0);
    assert_eq!(taper(7), 0.0);

    // The spelling this replaced: the cubic left wide, everything else identical.
    let wide = |to: f32, t: f32| {
        let t = t as f64;
        let cubic = -2.0 * t * t * t + 3.0 * (t * t);
        (to as f64 * cubic) as f32
    };
    for i in 0..8 {
        let t = inverse_lerp(7.0, 0.0, i as f32);
        assert_eq!(smooth_step(0.0, 2.0, t), wide(2.0, t), "seventh {i}");
        assert_eq!(smooth_step(0.0, 1.0, t), wide(1.0, t), "seventh {i}");
    }
}
