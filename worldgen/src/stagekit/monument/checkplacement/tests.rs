use super::*;

#[test]
fn the_default_tier_masks_all_three_tiers() {
    assert_eq!(tier_to_mask(-1), 0x1C00_0000);
    assert_eq!(tier_to_mask(1 | 2 | 4), 0x1C00_0000);
    // A prefab dumped with Tier 0 masks to nothing, so CheckPlacement can never pass.
    assert_eq!(tier_to_mask(0), 0);
}

/// `GetPoint` with `y = 0` drops the `up` term exactly, so the ground corners of an unrotated box
/// are its position plus or minus the extents — no rounding to argue about.
#[test]
fn ground_corners_are_the_footprint() {
    let obb = Obb::new(
        crate::unity::v3(100.0, 7.0, -50.0),
        crate::unity::v3(1.0, 1.0, 1.0),
        crate::unity::quat::IDENTITY,
        Bounds::from_size(Vec3::default(), crate::unity::v3(120.0, 40.0, 120.0)),
    );
    assert_eq!(obb.get_point(-1.0, 0.0, -1.0), crate::unity::v3(40.0, 7.0, -110.0));
    assert_eq!(obb.get_point(1.0, 0.0, 1.0), crate::unity::v3(160.0, 7.0, 10.0));
    // y survives untouched: the height of the corner is the candidate's own height.
    assert_eq!(obb.get_point(1.0, 0.0, -1.0).y, 7.0);
}
