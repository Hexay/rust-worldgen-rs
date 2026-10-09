use super::pivot_rejects;

/// `SeedRandom.Value` for raw draw u = 2748779264 lands exactly on fl32(0.8²), the f32 square
/// rounded up; the exact square is below it. Wide rejects the site, an f32 product accepts it.
#[test]
fn pivot_roll_compares_the_exact_square() {
    let roll = std::hint::black_box(2748779264u32) as f32 * 2.3283064E-10f32;
    let factor = std::hint::black_box(0.8f32);
    assert_eq!(roll, factor * factor, "the roll must sit on the f32 square for this to test anything");
    assert!(!(factor * factor < roll), "the f32 spelling accepts");
    assert!(pivot_rejects(factor, roll));
}
