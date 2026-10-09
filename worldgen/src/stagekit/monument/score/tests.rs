use super::*;

fn info(same: f32, different: f32) -> DistanceInfo {
    DistanceInfo { min_same_type: same, min_different_type: different, ..Default::default() }
}

#[test]
fn the_base_is_a_hundred_thousand_times_the_fourth_power() {
    // MonumentDump already applied the Low-vs-Priority+1 fallback, so these are num4 values.
    assert_eq!(priority_base(1), 100_000);
    assert_eq!(priority_base(3), 8_100_000);
    assert_eq!(priority_base(5), 62_500_000);
}

/// The adjustment is `round(sqrt(s)² · 2)`, not `round(s · 2)`. The round trip through
/// `Mathf.Sqrt` loses bits, so the two disagree on real inputs — this pins one such input.
#[test]
fn the_sqrt_round_trip_is_not_the_squared_distance() {
    let squared = 34_646_871.0f32;
    let root = crate::unity::sqrt(squared);
    let settings = Settings { distance_same_type: DistanceMode::Max, ..Default::default() };

    let ported = score(&settings, &info(root, f32::MAX), 0, Scoring::Legacy);
    let simplified = round_to_int((squared as f64 * 2.0) as f32);
    assert_ne!(ported, simplified);
    assert_eq!(ported, round_to_int((root as f64 * root as f64 * 2.0) as f32));
}

/// `Any` is the enum's zero value and the serialised default, and it contributes nothing to the
/// score — so a stage left at the default scores purely on priority and same-type distance.
#[test]
fn distance_mode_any_leaves_the_base_untouched() {
    let settings = Settings {
        distance_same_type: DistanceMode::Any,
        distance_different_type: DistanceMode::Any,
        ..Default::default()
    };
    assert_eq!(score(&settings, &info(100.0, 200.0), 100_000, Scoring::Legacy), 100_000);
    assert_eq!(score(&settings, &info(100.0, 200.0), 100_000, Scoring::P287(1000.0)), 100_000);
}

/// The one record that showed the 287 scorer is a different formula, not a rounding difference:
/// order 59 of `1000-12345-full`, candidate 0. Base 8 100 000, `minDistanceDifferentType` 62.742 at
/// `DistanceDifferentType = Max`. Legacy adds `round(62.742²)` = 3937; 287 adds
/// `round(8100000 · (62.742/1000)² / 60)` = 531, which is what the game recorded.
#[test]
fn the_287_term_is_a_fraction_of_the_base_not_the_squared_distance() {
    let settings = Settings {
        distance_same_type: DistanceMode::Max,
        distance_different_type: DistanceMode::Max,
        ..Default::default()
    };
    let one = info(f32::MAX, 62.742);
    assert_eq!(score(&settings, &one, 8_100_000, Scoring::Legacy), 8_103_937);
    assert_eq!(score(&settings, &one, 8_100_000, Scoring::P287(1000.0)), 8_100_531);
    // The same-type term carries weight 2 — applied *inside* the `RoundToInt`, so it is not twice
    // the rounded different-type term: 1062.8 rounds to 1063, where 2 * 531 would be 1062.
    let same = info(62.742, f32::MAX);
    assert_eq!(score(&settings, &same, 8_100_000, Scoring::P287(1000.0)) - 8_100_000, 1063);
}

/// An empty world leaves both sentinels in place, and the reject compares `float.MaxValue` against
/// the minimum — which passes. A stage that placed nothing must not reject its first candidate.
#[test]
fn the_sentinels_pass_the_hard_minimum_and_skip_the_adjustment() {
    let settings = Settings::default();
    let empty = DistanceInfo::default();
    assert!(!too_close(&settings, &empty, None));
    assert_eq!(score(&settings, &empty, 100_000, Scoring::Legacy), 100_000);
}

#[test]
fn the_hard_minimum_rejects_inside_the_ring_only() {
    let settings = Settings { min_distance_same_type: 500, ..Default::default() };
    assert!(too_close(&settings, &info(499.999_97, f32::MAX), None));
    assert!(!too_close(&settings, &info(500.0, f32::MAX), None));
}
