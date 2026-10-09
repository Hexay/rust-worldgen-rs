use super::*;

/// A 10 m cube rotated 90° about y, 2 m padding: inside rejects, the padding band rejects, beyond
/// it passes — and the sphere pre-test must not short-circuit a point inside the box's reach.
#[test]
fn is_valid_rejects_inside_the_padded_box() {
    let rotation = Quat::euler(0.0, 90.0, 0.0);
    let obb = Obb::new(v3(100.0, 0.0, 50.0), v3(1.0, 1.0, 1.0), rotation, v3(0.0, 0.0, 0.0), v3(10.0, 10.0, 10.0));
    let radius = obb.extents.magnitude();
    let volumes = [Volume { obb, radius }];
    assert!(!is_valid(&volumes, 2.0, v3(100.0, 0.0, 50.0)));
    assert!(!is_valid(&volumes, 2.0, v3(106.5, 0.0, 50.0)));
    assert!(is_valid(&volumes, 2.0, v3(107.5, 0.0, 50.0)));
    assert!(is_valid(&volumes, 2.0, v3(200.0, 0.0, 50.0)));
}

#[test]
fn closest_point_is_the_target_inside_and_clamped_outside() {
    let obb = Obb::new(v3(0.0, 0.0, 0.0), v3(1.0, 1.0, 1.0), crate::unity::quat::IDENTITY, v3(0.0, 0.0, 0.0), v3(2.0, 2.0, 2.0));
    let inside = v3(0.5, -0.5, 0.25);
    assert_eq!(obb.closest_point(inside), inside);
    assert_eq!(obb.closest_point(v3(3.0, 0.5, 0.0)), v3(1.0, 0.5, 0.0));
}
