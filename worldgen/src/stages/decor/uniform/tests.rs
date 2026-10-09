use super::*;

/// The grid walk is the part with no oracle short of a full replay: a site count that is one row
/// out changes every draw after it, and the symptom is a total mismatch rather than a near miss.
#[test]
fn the_grid_visits_ceil_size_over_distance_sites_per_axis() {
    // `-500 .. 500` stepping 1.5 — the walk is `while column < x1`, so the last site is the largest
    // multiple of the step strictly below the bound.
    let count = |size: f32, step: f32| {
        let x0 = -size / 2.0;
        let x1 = narrow(x0, size);
        let mut n = 0u32;
        let mut column = x0;
        while column < x1 {
            n += 1;
            column = narrow(column, step);
        }
        n
    };
    assert_eq!(count(1000.0, 1.5), 667);
    assert_eq!(count(1000.0, 1.0), 1000);
    assert_eq!(count(4500.0, 1.0), 4500);
    assert_eq!(count(4500.0, 3.0), 1500);
}

/// `narrow` is a float local store, not an f64 add — the accumulator must stay in f32 or the walk
/// drifts away from the game's after a few thousand steps.
#[test]
fn the_accumulator_stays_in_f32() {
    let mut column = -2250.0f32;
    for _ in 0..1000 {
        column = narrow(column, 1.5);
    }
    assert_eq!(column, -750.0f32);

    // A step that is not representable accumulates error, and that error is part of the answer.
    let mut drifting = 0.0f32;
    for _ in 0..1000 {
        drifting = narrow(drifting, 0.1);
    }
    assert_ne!(drifting, 100.0f32);
}
