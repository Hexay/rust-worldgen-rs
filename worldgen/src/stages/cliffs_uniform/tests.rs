use super::{ROTATION_X, ROTATION_Z};

mod speculation;

/// `for (j = 0; j <= 12; j += 4)` and `for (k = 0; k <= 12; k += 2)`, times the two sign loops.
/// 112 is the number the probe's funnel divides by, so getting it wrong shows up as a ratio rather
/// than as a wrong placement.
#[test]
fn the_orientation_search_is_112_wide() {
    assert_eq!(ROTATION_Z.len() * ROTATION_X.len() * 2 * 2, 112);
}

/// The signs multiply the angle, so `l = -1, j = 0` and `l = 1, j = 0` are the same rotation. The
/// duplicates are real — the game evaluates them — and they are why a tie must keep the incumbent.
#[test]
fn the_sign_loops_duplicate_the_zero_angles() {
    let mut seen = std::collections::HashSet::new();
    for &j in &ROTATION_Z {
        for &k in &ROTATION_X {
            for l in [-1, 1] {
                for m in [-1, 1] {
                    seen.insert((m * k, l * j));
                }
            }
        }
    }
    // 13 distinct x angles (0, +-2 .. +-12) by 7 distinct z angles (0, +-4, +-8, +-12).
    assert_eq!(seen.len(), 13 * 7, "distinct angle pairs out of 112 evaluated");
}
