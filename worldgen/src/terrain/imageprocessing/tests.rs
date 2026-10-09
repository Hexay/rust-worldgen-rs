use super::*;

/// The window really is `[j - radius, j + radius]` clamped to the map, which is what the prefill of
/// `radius` items plus the `j > radius` pop encodes. Off by one either way and the dilated band is
/// the wrong width, which no amount of staring at the C# settles.
#[test]
fn dilation_reaches_exactly_radius() {
    const SEED: i32 = 1;
    const MARK: i32 = 2;
    for radius in [1usize, 3, 6] {
        let len = 32;
        let mut map = vec![0i32; len * len];
        map[16 * len + 16] = SEED;
        // The mark bit is in the mask, as it is at every real call site — that is what turns the
        // two passes into a square.
        dilate_2d(&mut map, len, len, SEED | MARK, radius, |map, a, b| map[a * len + b] |= MARK);

        for z in 0..len {
            for x in 0..len {
                let inside = z.abs_diff(16) <= radius && x.abs_diff(16) <= radius;
                let marked = map[z * len + x] & MARK != 0;
                assert_eq!(marked, inside, "radius {radius} cell ({x}, {z})");
            }
        }
    }
}

/// Rows then columns compose to a square, because the column pass consumes what the row pass
/// wrote. Two independent radius-r passes would give a plus; the corner is the discriminator.
#[test]
fn the_passes_compose_into_a_square_not_a_plus() {
    const BIT: i32 = 1;
    let len = 16;
    let mut map = vec![0i32; len * len];
    map[8 * len + 8] = BIT;
    dilate_2d(&mut map, len, len, BIT, 3, |map, a, b| map[a * len + b] |= BIT);
    assert_ne!(map[5 * len + 5] & BIT, 0, "the far corner is only reachable through the feedback");
}

/// Within one pass the window has already read `radius` ahead of the written cell, so a cell never
/// sees its own line's new bits. Run a single row: with feedback the whole row would fill; without
/// it only the seed's neighbourhood does.
#[test]
fn a_row_never_sees_its_own_new_bits() {
    const BIT: i32 = 1;
    let len = 16;
    let mut map = vec![0i32; len];
    map[2] = BIT;
    dilate_2d(&mut map, 1, len, BIT, 1, |map, _, b| map[b] |= BIT);
    let filled: Vec<usize> = (0..len).filter(|i| map[*i] != 0).collect();
    assert_eq!(filled, vec![1, 2, 3]);
}

#[test]
fn max_queue_tracks_the_window_maximum() {
    let mut queue = MaxQueue::default();
    for value in [3, 1, 4, 1, 5] {
        queue.push(value);
    }
    assert_eq!(queue.max(), 5);
    queue.pop();
    queue.pop();
    assert_eq!(queue.max(), 5);
    for _ in 0..2 {
        queue.pop();
    }
    assert_eq!(queue.max(), 5);
}

/// The monotone deque must drop values strictly smaller than the incoming one (`<`, not `<=`).
#[test]
fn max_queue_slides() {
    let mut queue = MaxQueue::default();
    for value in [1, 3, 2] {
        queue.push(value);
    }
    assert_eq!(queue.max(), 3);
    queue.pop();
    assert_eq!(queue.max(), 3);
    queue.pop();
    assert_eq!(queue.max(), 2);
    queue.pop();
    assert_eq!(queue.max(), 0);
}

/// Duplicates must survive the deque, otherwise a window of equal values loses its maximum early.
#[test]
fn max_queue_keeps_duplicates() {
    let mut queue = MaxQueue::default();
    queue.push(5);
    queue.push(5);
    queue.pop();
    assert_eq!(queue.max(), 5);
}

/// A one-row map: the fill must walk left from the seed, cover the whole run, and stop at the gap.
#[test]
fn flood_fill_covers_the_connected_run_only() {
    let mut marked = vec![false; 8];
    let solid = [true, true, true, false, true, true, false, true];
    flood_fill_2d(
        2,
        0,
        8,
        1,
        &mut marked,
        |marked: &Vec<bool>, x, _| solid[x as usize] && !marked[x as usize],
        |marked: &mut Vec<bool>, x, _| marked[x as usize] = true,
    );
    assert_eq!(marked, vec![true, true, true, false, false, false, false, false]);
}

/// Rows joined only through column 1 — the fill must cross rows via the pushed seed, and must not
/// leak into the disconnected cell at (2, 2). A square map on purpose: `y < len1 - 1` means a
/// non-square fixture indexes off the end of the map, which is the C# quirk noted on the function.
#[test]
fn flood_fill_crosses_rows() {
    #[rustfmt::skip]
    let solid = [
        true,  true,  false,
        false, true,  false,
        false, false, true,
    ];
    let mut marked = vec![false; 9];
    flood_fill_2d(
        0,
        0,
        3,
        3,
        &mut marked,
        |marked: &Vec<bool>, x, z| solid[(z * 3 + x) as usize] && !marked[(z * 3 + x) as usize],
        |marked: &mut Vec<bool>, x, z| marked[(z * 3 + x) as usize] = true,
    );
    #[rustfmt::skip]
    let want = vec![
        true,  true,  false,
        false, true,  false,
        false, false, false,
    ];
    assert_eq!(marked, want);
}

/// The stack is LIFO and `check` reads what `action` writes, so traversal order decides the
/// result. A queue substitution is not a refactor: pin the exact fill order on a shape where the
/// two disagree about which seed reaches a cell first.
#[test]
fn the_fill_records_a_lifo_visit_order() {
    let mut visited: Vec<(i32, i32)> = Vec::new();
    flood_fill_2d(
        1,
        1,
        3,
        3,
        &mut visited,
        |visited: &Vec<(i32, i32)>, x, z| !visited.contains(&(x, z)),
        |visited: &mut Vec<(i32, i32)>, x, z| visited.push((x, z)),
    );
    assert_eq!(
        visited,
        vec![(0, 1), (1, 1), (2, 1), (0, 2), (1, 2), (2, 2), (0, 0), (1, 0), (2, 0)],
        "the row below is popped before the row above, because it was pushed last"
    );
}
