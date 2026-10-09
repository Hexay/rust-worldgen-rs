//! The road ring's only primitive of its own is the per-cell jitter draw, which is what makes the
//! costmap seed-dependent where the rail one is not.

use crate::math::seed;
use crate::stages::rail::ring::costmap;

#[test]
fn jitter_draws_once_per_cell_in_scan_order() {
    let res = costmap::resolution(4500);
    let mut seed = 1370u32;
    let first = seed::range_i32(&mut seed, 100, 200);
    assert!((100..200).contains(&first));

    // 360,000 cells at size 4500, one draw each — the count is what a stage that branched before
    // drawing would get wrong, and it desynchronises every later cell.
    let mut seed = 1370u32;
    for _ in 0..res * res {
        seed::range_i32(&mut seed, 100, 200);
    }
    let mut reference = 1370u32;
    for _ in 0..res * res {
        seed::xorshift(&mut reference);
    }
    assert_eq!(seed, reference);
}
