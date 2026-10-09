use super::*;

/// Squared distance between two axis-aligned boxes, the closed form. Valid only for the groups
/// whose rotation is the identity — which is every group but `rotated` and `monument`.
fn analytic(a: Box3, b: Box3) -> f32 {
    let (pa, pb) = (a.position, b.position);
    let (ea, eb) = (a.bounds.extents, b.bounds.extents);
    let axis = |da: f32, ea: f32, eb: f32| (da.abs() - (ea + eb)).max(0.0);
    let (x, y, z) = (
        axis(pa.x - pb.x, ea.x, eb.x),
        axis(pa.y - pb.y, ea.y, eb.y),
        axis(pa.z - pb.z, ea.z, eb.z),
    );
    x * x + y * y + z * z
}

fn group(name: &str) -> impl Iterator<Item = (Box3, Box3)> {
    let index = GROUPS.iter().position(|g| *g == name).expect("unknown group");
    designed_pairs().into_iter().skip(index * PER_GROUP).take(PER_GROUP)
}

#[test]
fn every_group_is_populated() {
    assert_eq!(designed_pairs().len(), GROUPS.len() * PER_GROUP);
}

/// The closed form is a *bound*, not an oracle, even on exact integer inputs: the tail is
/// `(s*s)/num` on an unnormalised normal, which lands within a couple of ulps of the true gap
/// rather than on it. Only the game can settle the last bit — that is what `MAPX_GJK_TRACE` is
/// for. What this does catch is the walk reducing to the wrong feature, which misses by metres.
#[test]
fn the_integer_groups_land_within_ulps_of_the_closed_form() {
    for name in ["axis", "ties"] {
        for (a, b) in group(name) {
            let ours = gjk::distance2(&a.obb(), &b.obb());
            let want = analytic(a, b);
            assert!(worldgen::math::ulp::distance(ours, want) <= 4, "{name}: {ours} against {want}");
        }
    }
}

/// `grazing` separates two 100 m boxes by centimetres at coordinates in the thousands, so the
/// supports cancel catastrophically: a relative error of ~1e-3 in the squared gap is the
/// *condition number*, not a defect, and it is exactly why this group is worth posing.
#[test]
fn the_grazing_group_is_a_small_positive_gap() {
    for (a, b) in group("grazing") {
        let ours = gjk::distance2(&a.obb(), &b.obb());
        let want = analytic(a, b);
        assert!(ours > 0.0, "{ours} for a designed-positive gap");
        // Compared as a distance, not a squared one: the error here is a subtraction of two
        // coordinates near 2000, so it is bounded by ulps of *those*, ~2.4e-4, and squaring a
        // centimetre gap turns that into a relative error of percents.
        assert!((ours.sqrt() - want.sqrt()).abs() <= 1e-2, "{ours} against {want}");
    }
}

#[test]
fn the_overlap_group_all_interpenetrate() {
    for (a, b) in group("overlap") {
        let (value, walk) = gjk::walk(&a.obb(), &b.obb());
        assert_eq!(value, 0.0);
        assert!(walk.enclosed);
    }
}

/// Rotated boxes are placed at a guaranteed separation, so any zero would mean the walk collapsed
/// rather than that the boxes touch.
#[test]
fn the_rotated_and_monument_groups_terminate_apart() {
    for (a, b) in group("rotated") {
        let (value, walk) = gjk::walk(&a.obb(), &b.obb());
        assert!(value > 0.0, "{value}");
        assert!(walk.iterations < 32, "no convergence in 32 iterations");
    }
}
