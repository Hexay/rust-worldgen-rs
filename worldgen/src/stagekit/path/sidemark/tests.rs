use super::*;

const RIVER: i32 = 16384;
const RIVERSIDE: i32 = 32768;

/// The window `Dilate2D` slides is `[i - radius, i + radius]`, clamped at both ends, and the side
/// bit seeds it too — the source mask is `River | Riverside`, not just `River`.
#[test]
fn dilate_window_is_symmetric_and_clamped() {
    const LEN: usize = 32;
    // A full square map: `Dilate2D`'s column prefill reads `radius` rows unconditionally, so a
    // single-row fixture would index off the end — the same shape assumption the C# makes.
    let reach = |at: usize, seed: i32| {
        let mut map = vec![0i32; LEN * LEN];
        map[16 * LEN + at] = seed;
        imageprocessing::dilate_2d(&mut map, LEN, LEN, RIVER | RIVERSIDE, DILATE_RADIUS, |map, a, b| {
            map[a * LEN + b] |= RIVERSIDE
        });
        (0..LEN).map(|i| map[16 * LEN + i] & RIVERSIDE != 0).collect::<Vec<_>>()
    };

    let hit = reach(10, RIVER);
    for (at, marked) in hit.iter().enumerate() {
        let expected = at >= 10 - DILATE_RADIUS && at <= 10 + DILATE_RADIUS;
        assert_eq!(*marked, expected, "at {at}");
    }

    let edge = reach(0, RIVERSIDE);
    assert!(edge[0]);
    assert!(edge[DILATE_RADIUS]);
    assert!(!edge[DILATE_RADIUS + 1]);
}
