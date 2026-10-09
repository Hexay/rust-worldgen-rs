//! The two primitives the carve rides on that are not obvious from the C#.

use crate::stagekit::path::PathInterpolator;
use crate::unity::{smooth_step, v3, UP};

/// `Mathf.SmoothStep` is the 3t²-2t³ Hermite, clamped — not a `Lerp`, and not `SmoothStep`'s
/// GLSL cousin with an edge pair. `SetHeight(x, z, height, opacity)` runs the carve's opacity
/// through it, so a linear blend would soften every bank by the wrong amount.
#[test]
fn smooth_step_is_the_clamped_hermite() {
    assert_eq!(smooth_step(0.0, 1.0, 0.0), 0.0);
    assert_eq!(smooth_step(0.0, 1.0, 1.0), 1.0);
    assert_eq!(smooth_step(0.0, 1.0, 0.5), 0.5);
    assert_eq!(smooth_step(0.0, 1.0, 0.25), 0.15625);
    // Clamped, so the carve cannot overshoot outside the fade band.
    assert_eq!(smooth_step(0.0, 1.0, 2.0), 1.0);
    assert_eq!(smooth_step(0.0, 1.0, -1.0), 0.0);
}

/// `Smoothen(8, Vector3.up)` moves y and leaves x and z bit-identical: the multiplier is
/// `LerpUnclamped(current, smoothed, 0)` on those axes. If it did not, every river node would
/// drift sideways once per pass and the carve would follow a different line.
#[test]
fn vertical_smoothing_leaves_xz_untouched() {
    let points = vec![v3(0.0, 0.0, 0.0), v3(10.0, 40.0, 3.0), v3(20.0, 0.0, 7.0), v3(30.0, 12.0, 9.0)];
    let mut path = PathInterpolator::new(points.clone());
    path.smoothen(8, UP);
    for (before, after) in points.iter().zip(&path.points) {
        assert_eq!(before.x, after.x);
        assert_eq!(before.z, after.z);
    }
    assert_ne!(points[1].y, path.points[1].y);
}
