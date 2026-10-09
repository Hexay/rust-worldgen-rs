use super::*;

/// Recomputing `1.0 - EPSILON` in f32 rounds to `0x3f7fff58`, the stored value — not the
/// neighbouring `0x3f7fff59`.
#[test]
fn parallel_cutoff_equals_one_minus_epsilon() {
    assert_eq!(PARALLEL.to_bits(), (1.0f32 - EPSILON).to_bits());
    assert_eq!(f32::from_bits(0x3f7f_ff59), 0.99999004602432250977);
}

/// The two magnitude helpers are the same computation. IEEE addition is commutative, so swapping
/// the first two addends of `(a + b) + c` cannot change a bit — only re-associating could. Pinned
/// as a test because the module documents them as a meaningful distinction.
#[test]
fn the_two_magnitude_orderings_cannot_differ() {
    for i in 0..5_000i32 {
        let v = Vec3 {
            x: i as f32 * 0.37 - 900.0,
            y: i as f32 * -1.9 + 3.0,
            z: i as f32 * 0.011,
        };
        assert_eq!(magnitude(v).to_bits(), magnitude_yfirst(v).to_bits());
    }
}
