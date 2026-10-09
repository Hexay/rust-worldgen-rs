use super::{site_count, try_filter_mode};
use crate::formats::json::Value;
use crate::stagekit::placer;

/// The probe writes `FilterMode` as a bare `-1` on some instances and as a name list on others.
/// `-1` is every bit set, which is not what any name list parses to.
#[test]
fn filter_mode_reads_both_spellings() {
    let parse = |text: &str| try_filter_mode(Some(&Value::String(text.to_string())));
    assert_eq!(try_filter_mode(None), Ok(-1));
    assert_eq!(parse("-1"), Ok(-1));
    assert_eq!(parse("PivotPoint"), Ok(placer::PIVOT_POINT));
    assert_eq!(
        parse("PivotPoint, TerrainCheckPoints"),
        Ok(placer::PIVOT_POINT | placer::TERRAIN_CHECK_POINTS)
    );
}

/// A renamed or added member must stop the stage, not silently read as every mode.
#[test]
fn unknown_mode_names_are_errors() {
    assert!(try_filter_mode(Some(&Value::String("PivotPoints".to_string()))).is_err());
    use crate::prefab::terrainanchor::AnchorMode;
    assert_eq!(AnchorMode::parse(None), Ok(AnchorMode::MinimizeError));
    assert_eq!(AnchorMode::parse(Some("MaximizeHeight")), Ok(AnchorMode::MaximizeHeight));
    assert!(AnchorMode::parse(Some("MaximiseHeight")).is_err());
}

/// The site count is the whole stage: it is the draw budget, so one site out shifts every later
/// position. Both rounding directions are exercised at 4500 — 25312.5 ties down, 7087.5 ties up —
/// which is only true under banker's rounding of a value narrowed to f32 exactly once.
#[test]
fn site_count_matches_the_four_instances() {
    // 'Rock Formations', 'Rock Formations Arctic', 'Medium Rock Formations', 'Icebergs'.
    for (density, at_1000, at_4500) in
        [(1250.0, 1250, 25312), (5000.0, 5000, 101250), (500.0, 500, 10125), (350.0, 350, 7088)]
    {
        assert_eq!(site_count(density, 1000.0, 1000.0), at_1000, "density {density} at 1000");
        assert_eq!(site_count(density, 4500.0, 4500.0), at_4500, "density {density} at 4500");
    }
}

/// `1E-06f` is not 1e-6, and the product is below the tie rather than on it — so a chain evaluated
/// in f32 throughout, or one that never narrows, lands on a different integer at size 4500.
#[test]
fn the_tie_needs_the_wide_product_narrowed_once() {
    let f32_chain = 1250.0f32 * 4500.0f32 * 4500.0f32 * 1E-06f32;
    assert_eq!(f32_chain, 25312.5, "the f32 chain reaches the tie too");
    // Away-from-zero rounding of that tie is 25313; the game's RoundToInt gives 25312.
    assert_eq!(f32_chain.round(), 25313.0);
    assert_eq!(site_count(1250.0, 4500.0, 4500.0), 25312);
}
