use super::world_maps;
use crate::terrain::context::Context;
use crate::terrain::POSITION_Y;

/// The only non-vacuous check available for this stage. `stage --order` scores it against the map
/// snapshots, and those are identical either side of a stage whose `Process` copies maps *out* —
/// so identity would pass. What the stage really produces is the six `World` blobs, and the trace
/// records them under `layers/`. Every byte of all six, at both sizes, against the map state at the
/// stage's own boundary.
///
/// Opt-in via `cargo test -- --ignored`: this reads ~150 MB at size 4500.
#[test]
#[ignore = "slow: reads ~150 MB at size 4500; needs MAPX_TRACES"]
fn the_world_layers_match_the_boundary_maps() {
    let mut ran = 0;
    for (name, size, stage) in
        [("25675327-1000-12345", 1000u32, "351-GenerateTextures"), ("25675327-4500-1337", 4500, "7221-GenerateTextures")]
    {
        let trace = crate::testkit::trace(name);
        let boundary = trace.join("snapshots").join(stage);
        let input = Context::load(size, POSITION_Y, &boundary).expect("the -out snapshot");
        for (layer, bytes) in world_maps(&input).expect("the six World maps") {
            let captured = std::fs::read(trace.join("layers").join(format!("{layer}.bin")))
                .unwrap_or_else(|e| panic!("{name} layers/{layer}.bin: {e}"));
            assert_eq!(bytes.len(), captured.len(), "{name} {layer}: length");
            assert!(bytes == captured, "{name} {layer}: bytes differ");
            ran += 1;
        }
    }
    assert!(ran > 0, "no World layer was compared — the test proved nothing");
}
