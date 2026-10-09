use super::*;

fn axis_box(position: Vec3, extents: Vec3) -> Obb {
    Obb::new(
        position,
        v3(1.0, 1.0, 1.0),
        crate::unity::quat::IDENTITY,
        Bounds { center: Vec3::default(), extents },
    )
}

/// These are not oracle tests — the game has not answered anything yet. They pin the cases whose
/// answer is analytically exact, so a structural mistake shows up without a server.
#[test]
fn separated_axis_aligned_boxes_give_the_analytic_gap() {
    let a = axis_box(v3(0.0, 0.0, 0.0), v3(2.0, 2.0, 2.0));
    // Face to face along x with a gap of 3: the closest features are two parallel faces.
    let b = axis_box(v3(7.0, 0.0, 0.0), v3(2.0, 2.0, 2.0));
    assert_eq!(distance2(&a, &b), 9.0);
    assert_eq!(distance2(&b, &a), 9.0);

    // Corner to corner: (3,4,0) apart, so 25.
    let c = axis_box(v3(7.0, 8.0, 0.0), v3(2.0, 2.0, 2.0));
    assert_eq!(distance2(&a, &c), 25.0);
}

#[test]
fn overlapping_and_touching_boxes_are_zero() {
    let a = axis_box(v3(0.0, 0.0, 0.0), v3(2.0, 2.0, 2.0));
    assert_eq!(distance2(&a, &axis_box(v3(1.0, 0.0, 0.0), v3(2.0, 2.0, 2.0))), 0.0);
    assert_eq!(distance2(&a, &axis_box(v3(4.0, 0.0, 0.0), v3(2.0, 2.0, 2.0))), 0.0);
    assert_eq!(distance2(&a, &a), 0.0);
}

/// The origin of the Minkowski difference is enclosed exactly when the boxes interpenetrate, and
/// that is the only path that leaves the simplex at size 4 — see `Tetrahedron`.
#[test]
fn overlap_exits_through_the_enclosure_path() {
    let a = axis_box(v3(0.0, 0.0, 0.0), v3(2.0, 2.0, 2.0));
    let (_, overlapping) = walk(&a, &axis_box(v3(1.0, 1.0, 1.0), v3(2.0, 2.0, 2.0)));
    assert!(overlapping.enclosed);
    assert_eq!(overlapping.size, 4);

    let (_, apart) = walk(&a, &axis_box(v3(9.0, 0.0, 0.0), v3(2.0, 2.0, 2.0)));
    assert!(!apart.enclosed);
}

/// `Support` keeps the running best on strict `>`, so a face whose four corners tie resolves to
/// the first in the corner order. Every axis-aligned pair hits this.
#[test]
fn support_ties_keep_the_earlier_vertex() {
    let unit = axis_box(v3(0.0, 0.0, 0.0), v3(1.0, 1.0, 1.0));
    // +x ties across all four corners of the +x face; corner 0 is (+x, +y, +z).
    assert_eq!(support(&unit.corners(), v3(1.0, 0.0, 0.0)), v3(1.0, 1.0, 1.0));
    // A direction of zero ties across all eight.
    assert_eq!(support(&unit.corners(), Vec3::default()), v3(1.0, 1.0, 1.0));
}

/// The constructor is managed, so `rotation * Vector3.forward` goes through the widened
/// [`crate::unity::quat`] path. A 90 degree yaw has an exact answer either way, which is what makes it a
/// usable check of the axis convention rather than of the arithmetic.
#[test]
fn a_quarter_turn_swaps_the_forward_and_right_axes() {
    let obb = Obb::new(
        Vec3::default(),
        v3(1.0, 1.0, 1.0),
        Quat::euler(0.0, 90.0, 0.0),
        Bounds::from_size(Vec3::default(), v3(2.0, 2.0, 2.0)),
    );
    let close = |a: Vec3, b: Vec3| (a - b).sqr_magnitude() < 1e-12;
    assert!(close(obb.forward, v3(1.0, 0.0, 0.0)));
    assert!(close(obb.right, v3(0.0, 0.0, -1.0)));
    assert_eq!(obb.extents, v3(1.0, 1.0, 1.0));
}

/// `Bounds.center` is rotated and offset into `position`, so an off-centre box is not at its own
/// transform. Nineteen of the 82 prefabs carry a zero bounds; the rest do not.
#[test]
fn an_off_centre_bounds_moves_the_box_not_the_transform() {
    let obb = Obb::new(
        v3(10.0, 0.0, 0.0),
        v3(2.0, 2.0, 2.0),
        crate::unity::quat::IDENTITY,
        Bounds::from_size(v3(1.0, 0.0, 0.0), v3(2.0, 2.0, 2.0)),
    );
    assert_eq!(obb.position, v3(12.0, 0.0, 0.0));
    assert_eq!(obb.extents, v3(2.0, 2.0, 2.0));
}
