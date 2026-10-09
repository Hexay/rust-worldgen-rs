use super::*;
use crate::formats::addprefab::Added;

/// 2000/777's underwater lab: the entrance is a child 8 m up, and the game's `transform.rotation`
/// (traces/25675327-2000-777-dungeon/dungeon.json) is the stored root walked down.
/// Decomposing the flattened matrix instead is an ulp out in w, enough to move segment yaws.
#[test]
fn entrance_walks_the_chain_from_the_stored_root() {
    let spawn = Added {
        category: "Monument".into(),
        id: 2859012016,
        position: v3(-860.5504, -49.990_795, 838.2482),
        euler: v3(-0.0, 94.893_036, 0.0),
        rotation: None,
        scale: v3(1.0, 1.0, 1.0),
    };
    let chain = [Level { rotation: crate::unity::quat::quat(-0.0, -0.0, -0.0, 1.0), scale: v3(1.0, 1.0, 1.0), position: v3(0.0, 8.0, 0.0) }];
    let root = spawn.transform_root();
    let rotation = world_rotation(root, &chain);
    let position = world_position(root, &chain);
    // The dump's x and z are -0.0; the sign never reaches a segment's euler, so only y and w are pinned to bits.
    assert_eq!((rotation.x, rotation.z), (0.0, 0.0));
    assert_eq!([rotation.y.to_bits(), rotation.w.to_bits()], [0x3f3c_94dc, 0x3f2d_2091]);
    assert_eq!(position, v3(-860.5504, -41.990_795, 838.2482));
}
