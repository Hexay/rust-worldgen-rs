use super::geometry::crossing;
use super::*;
use crate::unity::{v3, Vec3};

fn interpolator(points: Vec<Vec3>) -> PathInterpolator {
    let mut path = PathInterpolator::new(points);
    path.recalculate_tangents();
    path
}

/// A straight parent along +x through the origin, nodes 7.5 m apart; node 66 is x = 0.
fn parent() -> PathInterpolator {
    interpolator((0..=132).map(|i| v3(-495.0 + 7.5 * i as f32, 10.0, 0.0)).collect())
}

/// A spur heading +x that ends on the parent at the origin, on the `z > 0` side: `z = k x^2` puts
/// node `last - 16` (x = -120) at `14400 k` metres off the parent.
fn spur(k: f32) -> PathInterpolator {
    interpolator((0..=40).map(|i| {
        let x = -300.0 + 7.5 * i as f32;
        v3(x, 10.0, k * x * x)
    }).collect())
}

/// Designed: 7.2 m off at the sampled node, well over `width` 4, shallow enough for every angle
/// test. The spur ends on parent node 66 and runs back along it (`parentDirection` -1).
#[test]
fn a_spur_beside_its_parent_is_reshaped_onto_it() {
    let parent = parent();
    let mut path = spur(0.0005);
    let before = path.points.clone();
    assert!(try_align_connection(&mut path, &parent, 66, -1, 4.0));
    let last = path.points.len() - 1;
    assert_eq!(path.points[last], parent.points[66]);
    assert_eq!(path.points[..last - 15], before[..last - 15], "only the last 16 nodes move");
    // The endpoint was already on the parent; the 15 shaped nodes before it all move.
    assert!(path.points[last - 15..last].iter().zip(&before[last - 15..last]).all(|(a, b)| a != b));
    assert!(path.points.iter().all(|p| p.z >= 0.0), "the reshaped tail crossed the parent");
}

/// Control: a spur already on the parent's line has `|side| < width` and is left bit-identical.
#[test]
fn a_spur_on_its_parent_is_refused_and_untouched() {
    let parent = parent();
    let mut path = spur(0.0);
    let before = path.points.clone();
    assert!(!try_align_connection(&mut path, &parent, 66, -1, 4.0));
    assert_eq!(path.points, before);
}

#[test]
fn a_short_branch_is_refused() {
    let parent = parent();
    let mut path = interpolator((0..=32).map(|i| v3(7.5 * i as f32, 10.0, 20.0)).collect());
    assert!(!try_align_branch(&mut path, &parent, 40, 90, 4.0));
}

#[test]
fn crossing_needs_both_segments_to_straddle() {
    let x = [v3(-1.0, 0.0, -1.0), v3(1.0, 0.0, 1.0)];
    assert!(crossing(&x, &[v3(-1.0, 0.0, 1.0), v3(1.0, 0.0, -1.0)]));
    assert!(!crossing(&x, &[v3(-1.0, 0.0, 0.5), v3(0.0, 0.0, 1.5)]));
    // Touching at an endpoint counts: the C# compares `<= 0f`.
    assert!(crossing(&x, &[v3(1.0, 0.0, 1.0), v3(2.0, 0.0, 0.0)]));
}

#[test]
fn repeat_wraps_into_zero_to_length() {
    assert_eq!(crate::unity::repeat(-1.0, 10.0), 9.0);
    assert_eq!(crate::unity::repeat(25.0, 10.0), 5.0);
    assert_eq!(crate::unity::repeat(10.0, 10.0), 0.0);
}
