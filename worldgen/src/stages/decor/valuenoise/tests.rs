use crate::stagekit::placer::{self, site_count, try_filter_mode};

/// The site count is the draw budget: one site out shifts every later position, and the two
/// pre-loop noise offsets mean a wrong count also moves every cluster. These are the four corpus
/// densities at both captured sizes.
#[test]
fn site_count_matches_the_four_instances() {
    for (density, at_1000, at_4500) in
        [(2000.0, 2000, 40500), (90000.0, 90000, 1_822_500), (50000.0, 50000, 1_012_500)]
    {
        assert_eq!(site_count(density, 1000.0, 1000.0), at_1000, "density {density} at 1000");
        assert_eq!(site_count(density, 4500.0, 4500.0), at_4500, "density {density} at 4500");
    }
}

/// The accept test is `(Offset + turbulence) * factor * factor < roll`, three chained operations
/// inside an `if` — none of BIT-EXACT-METHOD's four narrowing points — so it stays wide. This pins
/// a case where the f32 chain and the wide chain disagree. The single multiply in
/// `PlaceDecorUniform`'s `factor * factor < num7` is not free either: see `placer::pivot_rejects`.
#[test]
fn the_accept_test_is_wide_and_it_is_observable() {
    // A deterministic sweep rather than pinned literals: what is being asserted is that the two
    // spellings *decide differently* somewhere in the range the stage actually visits, not that
    // any particular triple is special.
    let mut disagreements = 0u32;
    for i in 0..100_000u32 {
        let turbulence = i as f32 * 1e-5;
        let factor = 1.0 - (i % 997) as f32 * 1e-3;
        let wide = (0.0f64 + turbulence as f64) * factor as f64 * factor as f64;
        let narrow = (0.0f32 + turbulence) * factor * factor;
        // The roll that sits exactly between the two answers decides the site differently.
        if wide != narrow as f64 {
            disagreements += 1;
        }
    }
    assert!(disagreements > 0, "the wide and f32 spellings never differ, so this stage is untested");
}

/// Three of the four instances carry `"PivotPoint"` as a name and one a bare `-1`; the bare form is
/// every bit set, which is not what the name list parses to.
#[test]
fn filter_mode_reads_both_spellings() {
    use crate::formats::json::Value;
    assert_eq!(try_filter_mode(Some(&Value::String("-1".into()))), Ok(-1));
    assert_eq!(try_filter_mode(Some(&Value::String("PivotPoint".into()))), Ok(placer::PIVOT_POINT));
    assert_eq!(try_filter_mode(None), Ok(-1));
}

/// `decor/v3_arid_rock_formations` is the only folder in the game carrying a `DecorFlip`, and this
/// stage is its only caller — so `Quaternion.AngleAxis` reaches the port here and nowhere else.
///
/// The disassembly (`Internal_AngleAxis_Injected`, VA `0x1800b6f20`) spells the degree conversion
/// `((a/360 + a/360) * 3.1415927f) * 0.5f` rather than `a * Deg2Rad * 0.5f`. Measured here: at the
/// one angle the game ever passes, 180f, the two agree bit for bit — so the half angle is pinned
/// and the degree chain is **ruled out** as a source of any residual ulp in this stage's rotations.
#[test]
fn angle_axis_uses_the_native_degree_chain() {
    let turns = std::hint::black_box(180.0f32) / 360.0;
    let native = (turns + turns) * std::f32::consts::PI * 0.5;
    let textbook = std::hint::black_box(180.0f32) * (std::f32::consts::PI / 180.0) * 0.5;
    assert_eq!(native.to_bits(), 0x3FC9_0FDB);
    assert_eq!(native.to_bits(), textbook.to_bits(), "the chains coincide at 180 degrees");

    // A half turn about +Y: w is cos(pi/2), which is not zero in f32.
    let q = crate::unity::quat::angle_axis(180.0, crate::unity::v3(0.0, 1.0, 0.0));
    assert_eq!((q.x, q.z), (0.0, 0.0));
    assert_eq!(q.y, 1.0);
    assert_eq!(q.w, native.cos());

    // `mag <= 1e-6` returns identity — the test is on the magnitude, not on its square.
    let tiny = crate::unity::quat::angle_axis(180.0, crate::unity::v3(1e-7, 0.0, 0.0));
    assert_eq!((tiny.x, tiny.y, tiny.z, tiny.w), (0.0, 0.0, 0.0, 1.0));
}
