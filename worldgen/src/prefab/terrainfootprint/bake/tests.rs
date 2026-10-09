use super::*;

#[test]
#[cfg_attr(not(bakes), ignore = "needs the bakes")]
fn the_baked_library_is_readable() {
    let library = Library::read(&crate::testkit::input("MAPX_FOOTPRINTS")).expect("read the footprint library");

    // Every prefab in `decor/hill_cliffs_small` carries one, which is why order 115 is the first
    // stage build 288 moves and order 113's `decor/cliff_hills` is not.
    let small = "assets/bundled/prefabs/autospawn/decor/hill_cliffs_small/rock_formation_small_a.prefab";
    let found = library.find(small).expect("hill_cliffs_small carries a footprint");
    assert!(found.ring.len() >= 3, "a fill needs a ring, got {}", found.ring.len());
    assert!(found.max_tilt_degrees > 0.0);

    // The key is case-insensitive because `assetrules` lowercases; a case-sensitive lookup silently
    // reports "no footprint", which is indistinguishable from a prefab that has none.
    assert!(library.find(&small.to_ascii_uppercase()).is_some());

    // `RejectAboveGap` is 0 on every footprint shipped today, so the gate never rejects and all of
    // the behaviour change is the fill. If this ever fails, the gate started moving placements
    // directly and `check`'s branch is live for the first time.
    let gated: Vec<&str> = library
        .prefabs
        .iter()
        .filter(|(_, list)| list.iter().any(|f| f.reject_above_gap > 0.0))
        .map(|(name, _)| name.as_str())
        .collect();
    assert!(gated.is_empty(), "RejectAboveGap is now nonzero on {gated:?}");
}

/// A prefab with no row has no footprint. The distinction matters: `find` returning `None` is the
/// answer for 4500-odd prefabs, not a miss to be reported.
#[test]
#[cfg_attr(not(bakes), ignore = "needs the bakes")]
fn an_unknown_prefab_has_no_footprint() {
    let library = Library::read(&crate::testkit::input("MAPX_FOOTPRINTS")).unwrap();
    assert!(library.find("assets/nothing/here.prefab").is_none());
}

/// Without a library every placer would skip the fill, so a missing one refuses rather than runs.
#[test]
fn a_missing_library_refuses() {
    assert!(load(None).is_err());
}
