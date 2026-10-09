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
    for (name, size, stage, later) in [
        ("25675327-1000-12345", 1000u32, "161-GenerateTerrainMesh", "172-ProcessProceduralObjects"),
        ("25675327-4500-1337", 4500, "161-GenerateTerrainMesh", "172-ProcessProceduralObjects"),
    ] {
        let trace = crate::testkit::trace(name);
        let captured = std::fs::read(trace.join("layers").join("terrain.bin"))
            .unwrap_or_else(|e| panic!("{name} layers/terrain.bin: {e}"));

        let boundary = trace.join("snapshots").join(stage);
        let input = Context::load(size, POSITION_Y, &boundary).expect("the -out snapshot");
        let (layer, bytes) = world_map(&input);
        assert_eq!(layer, "terrain");
        assert_eq!(bytes.len(), captured.len(), "{name} terrain: length");
        assert!(bytes == captured, "{name} terrain: bytes differ");

        let after = trace.join("snapshots").join(later);
        let post = Context::load(size, POSITION_Y, &after).expect("the later -out snapshot");
        assert!(
            world_map(&post).1 != captured,
            "{name}: terrain.bin also matches the post-bake height map, so this test is vacuous"
        );
    }
}
