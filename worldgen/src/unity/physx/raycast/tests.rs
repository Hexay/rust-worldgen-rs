use super::*;
use crate::unity::physx::Collider;

fn floor_at(y: f32) -> Object {
    let identity = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];
    Object {
        index: 0,
        name: String::new(),
        collider: Collider::Mesh,
        position: Vec3::default(),
        rotation: crate::unity::quat::quat(0.0, 0.0, 0.0, 1.0),
        scale: v3(1.0, 1.0, 1.0),
        exact_scale: None,
        local_to_world: identity,
        world_to_local: identity,
        bounds: (v3(0.0, y, 0.0), v3(1.0, y, 1.0)),
        bounds_size: v3(1.0, 0.0, 1.0),
        vertices: vec![v3(0.0, y, 0.0), v3(0.0, y, 1.0), v3(1.0, y, 0.0)],
        indices: vec![0, 1, 2],
    }
}

fn cast_down(max: f32, scale: Vec3) -> Option<f32> {
    let floor = floor_at(-5.0005);
    cast_mode(&floor, v3(0.25, 0.0, 0.25), v3(0.0, -1.0, 0.0), max, scale, Mode::DEFAULT, None)
}

/// The unit-scale path accepts strictly inside `maxDistance`, with no tolerance.
#[test]
fn a_unit_scale_cast_ends_strictly_at_max_distance() {
    let one = v3(1.0, 1.0, 1.0);
    assert_eq!(cast_down(crate::math::ulp::nudge(5.0005, 1), one), Some(-5.0005));
    assert_eq!(cast_down(5.0005, one), None, "a hit exactly at the end is a miss");
    assert_eq!(cast_down(5.0, one), None, "control: the retired `+1e-3` fit accepted this");
}

/// One ulp of scale leaves `isIdentity()`, and the skew path's reach gains `1e-3`.
#[test]
fn a_scaled_cast_reaches_1e_3_past_max_distance() {
    let off = v3(crate::math::ulp::nudge(1.0, 1), 1.0, 1.0);
    assert_eq!(cast_down(5.0, off).map(|y| (y + 5.0005).abs() < 1e-5), Some(true));
    assert_eq!(cast_down(4.998, off), None, "control: 2.5e-3 past the end is still a miss");
}

/// Every designed cast of `probe/RaycastTrace.cs` scored against the game; see `oracle::rays`.
#[cfg_attr(not(traces), ignore = "needs MAPX_TRACES")]
#[test]
fn raycast_oracle_is_bit_exact() {
    let dir = crate::testkit::trace("25675327-raycast-oracle");
    let (tallies, rules) = crate::oracle::rays::score(&dir.join("ray-in.bin"), &dir.join("ray-out.bin")).unwrap();
    for t in &tallies {
        assert!(t.both > 0, "{t:?}");
        assert_eq!((t.hit_miss, t.distance_off, t.point_off, t.triangle_off), (0, 0, 0, 0), "{t:?}");
    }
    // Rules in `RULES` order; [identity, skew]. Control: the retired fit loses on both paths.
    let (fit, skew, unit) = (rules[0], rules[1], rules[3]);
    assert!(fit[0] < unit[0] && fit[1] < skew[1], "{rules:?}");
    assert!(unit[0] > 0 && skew[1] > 0);
}
