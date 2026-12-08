use super::{builds_nothing, eligible};

/// `GenerateRailMeshes` at 12345/1000 sees 0 rails, so it claims the unchanged height map instead
/// of an empty `StageOut` (which the runner grades NO CLAIM). The control is 1337/4500 at the same
/// stage, which has rails, so the idle branch must not swallow it.
///
/// A missing boundary panics in `testkit::stage`, so it cannot pass.
#[test]
#[cfg_attr(not(traces), ignore = "needs MAPX_TRACES")]
fn rail_meshes_are_idle_only_without_rails() {
    for (name, size) in crate::testkit::WORLDS {
        let idle = size == 1000;
        let dir = crate::testkit::stage(&crate::testkit::port_trace(name), "GenerateRailMeshes-in");
        let rails = crate::stagekit::path::dump::read_lists(&dir, "Rail").expect("rail paths");
        assert_eq!(rails.is_empty(), idle, "{name}: {} rails", rails.len());
        assert_eq!(builds_nothing(&rails, false), idle, "{name}");
    }
}

#[test]
fn only_minor_roads_are_ineligible() {
    assert!(eligible(1, true));
    assert!(!eligible(2, true));
    assert!(!eligible(3, true));
    assert!(eligible(2, false), "rails have no hierarchy gate");
    assert!(builds_nothing(&[], true) && builds_nothing(&[], false));
}
