use super::*;

/// The shape every `monuments.json` outside the scoped folder has: the transform-walked arrays
/// are real, every attribute array is `null`.
const UNSCOPED: &str = r#"[{
    "name": "assets/bundled/prefabs/autospawn/monument/harbor/harbor_2.prefab",
    "folder": "assets/bundled/prefabs/autospawn/monument/harbor",
    "id": 2958463062,
    "pathConnects": [{"Type": "Boat", "$localPosition": {"x": 1.0, "y": 0.0, "z": 2.0}}],
    "environmentVolumes": [],
    "terrainAnchors": null, "terrainFilters": null, "terrainChecks": null,
    "terrainModifiers": null, "terrainPlacements": null, "waterChecks": null,
    "decorComponents": null, "environmentVolumeChecks": null
}]"#;

/// `MonumentDump` scopes the attribute walk to one folder and writes `null` for the rest, but it
/// walks the *transform* for `pathConnects` and `environmentVolumes` on every prefab. Counting
/// those two as evidence would make this flag read `true` for every prefab in the game.
///
/// That is not a cosmetic mis-report: `stage::load` gates on it, so a caller handed such
/// a dump would run the whole selection with empty `decorComponents` and empty `terrainAnchors` —
/// no `DecorSwim`, no `DecorAlign`, no anchored `y`.
#[test]
fn transform_walked_arrays_are_not_evidence_that_the_rules_were_captured() {
    let prefabs = read_text(UNSCOPED).unwrap();
    assert_eq!(prefabs.len(), 1);
    assert!(
        !prefabs[0].rules_captured,
        "a dump with real pathConnects and null attribute arrays must read as UNCAPTURED"
    );
    // The transform-walked data is still parsed — it is usable, it is just not the evidence.
    assert_eq!(prefabs[0].rules["pathConnects"].len(), 1);
    assert!(prefabs[0].rules["terrainAnchors"].is_empty());
}

#[test]
fn one_real_attribute_array_is_enough() {
    let scoped = UNSCOPED.replace(r#""terrainAnchors": null"#, r#""terrainAnchors": []"#);
    let prefabs = read_text(&scoped).unwrap();
    assert!(
        prefabs[0].rules_captured,
        "an empty-but-present attribute array means the walk happened and found nothing"
    );
}
