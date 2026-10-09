use super::*;
use super::prune::too_close_3d;

/// Both guards read `270400f` (520 m), not an older build's `67600f` (260 m), which lets starts
/// inside another river's exclusion zone through.
#[test]
fn river_spacing_is_the_games_270400_literal() {
    assert_eq!(RIVER_SPACING_SQR, 270400.0);
    assert_eq!(SELF_SPACING_SQR, 16900.0);

    for (dx, want) in [(300.0f32, true), (519.0, true), (521.0, false), (600.0, false)] {
        let a = v3(0.0, 0.0, 0.0);
        let b = v3(dx, 0.0, 0.0);
        assert_eq!(too_close_2d(a, b), want, "2d at {dx} m");
        assert_eq!(too_close_3d(a, b), want, "3d at {dx} m");
    }

    // Only the prune sees height, so a 500 m gap with a 200 m drop is far in 2D, near in 3D.
    let (a, b) = (v3(0.0, 0.0, 0.0), v3(500.0, 200.0, 0.0));
    assert!(too_close_2d(a, b));
    assert!(!too_close_3d(a, b));
}
