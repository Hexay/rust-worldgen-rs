use super::*;

#[test]
fn endpoints_are_exact() {
    assert_eq!(acos(1.0), 0.0);
    assert_eq!(acos(-1.0), PI_F);
    assert_eq!(acos(0.0), HALF_PI_F);
    assert!(acos(2.0).is_nan());
    assert!(acos(f32::NAN).is_nan());
}

/// This module exists because the player's `acosf` differs from this process's UCRT by a few ulps,
/// and that difference is the entire residual in `slerp`. Replacing the body with `x.acos()` — the
/// obvious "simplification" — is what this catches.
#[test]
fn differs_from_the_host_crt() {
    let differing = (1..10_000)
        .map(|i| i as f32 / 10_000.0)
        .filter(|&x| acos(x).to_bits() != x.acos().to_bits())
        .count();
    assert!(differing > 0, "crt::acos is bit-identical to f32::acos across [0, 1)");
}

/// Differing by a few ulps is the point; differing by more would mean the transcription is wrong.
#[test]
fn stays_within_a_few_ulps_of_the_f64_reference() {
    for i in -10_000..=10_000 {
        let x = i as f32 / 10_000.0;
        let reference = (x as f64).acos() as f32;
        let ulps = (acos(x).to_bits() as i64 - reference.to_bits() as i64).abs();
        assert!(ulps <= 4, "acos({x}) is {ulps} ulps from the reference");
    }
}
