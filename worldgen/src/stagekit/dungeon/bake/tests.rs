//! The libraries compose to the entrance the game recorded.
//!
//! Needs the two bakes (`MAPX_DUNGEON_PARTS`, `MAPX_PATH_CONNECTS`, from `tools/prefabbake`). The
//! assertion at the end fails when nothing was compared, because a test that silently compares an
//! empty list agrees with everything.

use super::*;
use crate::unity::v3;

/// `4500-1337-full2`'s first entrance, as `dungeon.json` records it.
///
/// The ferry terminal, placed at `(-1236, 15, 1980)` with one `Tunnel` connect at
/// `(-1236, 6.25, 1980)`. x and z are identical, so the `(0, -8.75, 0)` offset holds under any
/// rotation about Y — which is what makes this a check on the composition rather than on one pose.
const PREFAB: &str = "assets/bundled/prefabs/autospawn/monument/harbor/ferry_terminal_1.prefab";
const ENTRANCE: Vec3 = Vec3 { x: -1236.0, y: 15.0, z: 1980.0 };
const CONNECT: Vec3 = Vec3 { x: -1236.0, y: 6.25, z: 1980.0 };
/// The entrance's recorded rotation. Not near-identity — roughly 163° about Y — so a composition
/// that dropped or transposed the rotation would miss `CONNECT` rather than coincidentally hit it.
const ROTATION: Quat =
    Quat { x: 3.51051916e-15, y: -0.9893142, z: -5.90399e-15, w: 0.145799354 };

fn close(a: Vec3, b: Vec3) -> bool {
    (a.x - b.x).abs() < 1e-3 && (a.y - b.y).abs() < 1e-3 && (a.z - b.z).abs() < 1e-3
}

fn baked() -> Library {
    let (parts, connects) = (crate::testkit::input("MAPX_DUNGEON_PARTS"), crate::testkit::input("MAPX_PATH_CONNECTS"));
    Library::read(&parts, &connects).expect("bakes parse")
}

#[test]
#[cfg_attr(not(bakes), ignore = "needs the bakes")]
fn the_anchor_sits_8_75_above_its_tunnel_connect() {
    let library = baked();

    let anchors = library.anchors(PREFAB);
    assert_eq!(anchors.len(), 1, "the ferry terminal carries one DungeonGridInfo");
    let anchor = &anchors[0];
    assert_eq!(anchor.name, "entrance_ferry_terminal");

    // The prefab's other connects are the monument's own road, trail and power connections, which
    // belong to no entrance. The entrance owns exactly the one tunnel-node.
    let owned: Vec<&Connect> =
        library.connects(PREFAB).iter().filter(|c| c.anchor == Some(0)).collect();
    assert_eq!(owned.len(), 1, "the entrance owns one connect");
    assert_eq!(owned[0].name, "tunnel-node");
    assert!(
        library.connects(PREFAB).iter().any(|c| c.anchor.is_none()),
        "the monument's own road/power connects sit outside the entrance"
    );

    let anchor_at = crate::unity::matrix::decompose(&anchor.local).0;
    let connect_at = crate::unity::matrix::decompose(&owned[0].local).0;
    let drop = anchor_at.y - connect_at.y;
    assert!(
        (drop - 8.75).abs() < 1e-3,
        "the entrance sits 8.75 above its tunnel connect, not {drop}"
    );
    assert!(
        (anchor_at.x - connect_at.x).abs() < 1e-3 && (anchor_at.z - connect_at.z).abs() < 1e-3,
        "the offset is pure Y: {anchor_at:?} against {connect_at:?}"
    );
}

/// The composition lands on the world positions `dungeon.json` recorded.
///
/// The placement is taken from the entrance the game dumped, so this tests the library and the
/// compose, not the monument search that produced the pose.
#[test]
#[cfg_attr(not(bakes), ignore = "needs the bakes")]
fn the_library_composes_to_the_recorded_entrance() {
    let library = baked();
    let anchors = library.anchors(PREFAB);
    let Some(anchor) = anchors.first() else {
        panic!("the bake should carry the ferry terminal's entrance");
    };

    let owned: Vec<&Connect> = library
        .connects(PREFAB)
        .iter()
        .filter(|c| c.anchor == Some(0) && c.type_value == 3)
        .collect();
    assert_eq!(owned.len(), 1, "one Tunnel connect under the entrance");

    // Solved for the placement rather than assumed: it is whatever carries the anchor to the pose
    // the game recorded, so `entrance_world * anchor.local⁻¹`. The claim under test is that the SAME
    // placement carries the connect onto CONNECT — one free parameter fixed by the entrance, then
    // checked against a value it was not fitted to.
    let entrance_world = Matrix4x4::trs(ENTRANCE, ROTATION, v3(1.0, 1.0, 1.0));
    let placement = crate::unity::matrix::multiply(&entrance_world, &anchor.local.inverse());

    let anchor_back = crate::unity::matrix::decompose(&crate::unity::matrix::multiply(
        &placement,
        &anchor.local,
    ))
    .0;
    assert!(close(anchor_back, ENTRANCE), "the solved placement reproduces the entrance");

    let at = crate::unity::matrix::decompose(&crate::unity::matrix::multiply(
        &placement,
        &owned[0].local,
    ))
    .0;
    assert!(close(at, CONNECT), "the connect composes to {CONNECT:?}, got {at:?}");
}
