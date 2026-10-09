use super::{builds_nothing, eligible};

/// `GenerateRailMeshes` at 12345/1000 sees 0 rails, so it claims the unchanged height map instead
/// of an empty `StageOut` (which the runner grades NO CLAIM). The control is 1337/4500 at the same
/// stage: 37 rails, so the idle branch must not swallow it.
///
/// The count is asserted so a missing boundary cannot pass.
#[test]
#[cfg_attr(not(traces), ignore = "needs MAPX_TRACES")]
fn rail_meshes_are_idle_only_without_rails() {
    let traces = crate::testkit::traces();
    let mut ran = 0;
    for (name, boundary, idle) in [
        ("25675327-1000-12345", "166-GenerateRailMeshes-in", true),
        ("25675327-4500-1337", "166-GenerateRailMeshes-in", false),
    ] {
        let snapshots = std::path::Path::new(&traces).join(name).join("snapshots");
        let Some(dir) = crate::formats::snapshots::snapshot_dir(&snapshots, boundary) else { continue };
        let rails = crate::stagekit::path::dump::read_lists(&dir, "Rail").expect("rail paths");
        assert_eq!(rails.is_empty(), idle, "{name}: {} rails", rails.len());
        assert_eq!(builds_nothing(&rails, false), idle, "{name}");
        ran += 1;
    }
    assert_eq!(ran, 2, "a 25675327 rail boundary is missing — the test proved less than it claims");
}

#[test]
fn only_minor_roads_are_ineligible() {
    assert!(eligible(1, true));
    assert!(!eligible(2, true));
    assert!(!eligible(3, true));
    assert!(eligible(2, false), "rails have no hierarchy gate");
    assert!(builds_nothing(&[], true) && builds_nothing(&[], false));
}
