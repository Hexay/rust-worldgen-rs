use super::world_map;
use crate::terrain::context::Context;
use crate::terrain::POSITION_Y;

/// The only non-vacuous check for this stage: `stage --order` scores it against maps it does not
/// touch, so identity would pass there. What it really produces is the `terrain` blob in `World`.
///
/// The control is `assert_ne` against `ProcessProceduralObjects`' height a few orders later — if
/// that ever matched, `terrain` and `height` would be interchangeable and this test would be
/// proving nothing.
///
/// Opt-in via `cargo test -- --ignored`: this reads ~150 MB at size 4500.
#[test]
#[ignore = "slow: reads ~150 MB at size 4500; needs MAPX_TRACES"]
fn the_terrain_layer_is_the_height_map_at_this_boundary() {
    for (name, size) in crate::testkit::WORLDS {
        let trace = crate::testkit::port_trace(name);
        let captured = std::fs::read(trace.join("layers").join("terrain.bin"))
            .unwrap_or_else(|e| panic!("{name} layers/terrain.bin: {e}"));

        let boundary = crate::testkit::stage(&trace, "GenerateTerrainMesh");
        let input = Context::load(size, POSITION_Y, &boundary).expect("the -out snapshot");
        let (layer, bytes) = world_map(&input);
        assert_eq!(layer, "terrain");
        assert_eq!(bytes.len(), captured.len(), "{name} terrain: length");
        assert!(bytes == captured, "{name} terrain: bytes differ");

        // 27148878 also runs ProcessProceduralObjects at order 1; the post-bake one is the last.
        let after = crate::testkit::stages(&trace, "ProcessProceduralObjects").pop().expect("a ProcessProceduralObjects snapshot");
        let post = Context::load(size, POSITION_Y, &after).expect("the later -out snapshot");
        assert!(
            world_map(&post).1 != captured,
            "{name}: terrain.bin also matches the post-bake height map, so this test is vacuous"
        );
    }
}
