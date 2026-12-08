use super::*;
use crate::terrain::maps;
use crate::testkit::{port_trace, stage};
use std::path::Path;

/// Two all-core erosion runs at once deadlock (or panic on a zero `res`) inside the pool; production
/// never runs two, so the tests take turns.
static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn erode(dir: &Path) -> Output {
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let input = stage(dir, "GenerateErosion-in");
    let terrain = Terrain::new(1000, crate::terrain::POSITION_Y);
    let height = maps::read_i16(&input.join("height.bin")).expect("fixture height.bin");
    let topology = maps::read_i32(&input.join("topology.bin")).expect("fixture topology.bin");
    run(&Input {
        height: &height,
        topology: &topology,
        terrain: &terrain,
        ocean_level: 0.0,
        trig: Trig::Burst,
        par: Par::new(0),
        quirks: Quirks::default(),
        trace: Trace { hash: true, dump: &[] },
        profile: false,
        domains: false,
        activity: false,
        freeze: None,
        keep: super::Keep::ALL,
        backend: Backend::Cpu,
    })
}

fn assert_final_height(dir: &Path, output: &Output) {
    let expected = std::fs::read(stage(dir, "GenerateErosion").join("height.bin")).expect("fixture output");
    assert_eq!(maps::to_bytes_i16(&output.height), expected, "final height map differs");
}

/// `<build>-1000-12345-erosion`, all 512 iterations — the capture with `erosion/iterations.txt`.
/// ~25s single-threaded, so it is opt-in via `cargo test -- --ignored`.
///
/// Checks per-iteration state before the final map: the two can disagree, and a final-map-only
/// check would report a mid-simulation divergence as a whole-stage failure with no iteration to
/// blame.
#[test]
#[ignore = "slow: the full erosion run; needs MAPX_TRACES"]
fn matches_the_size_1000_capture_every_iteration() {
    let dir = port_trace("1000-12345-erosion");
    let output = erode(&dir);
    assert!(
        crate::oracle::verify::iterations(
            &output.iteration_hashes,
            &ARRAYS,
            &dir.join("erosion/iterations.txt")
        ),
        "per-iteration state diverged"
    );
    assert_final_height(&dir, &output);
}
