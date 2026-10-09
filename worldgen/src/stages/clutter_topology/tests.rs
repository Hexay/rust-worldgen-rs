use super::*;

fn dilate(map: &mut [i32], len: usize) {
    imageprocessing::dilate_2d(map, len, len, SEED_MASK, RADIUS, |map, first, second| {
        mark(map, first * len + second)
    });
}

/// The window really is `[j - radius, j + radius]` clamped to the map, which is what the prefill of
/// `radius` items plus the `j > radius` pop encodes. Off by one either way and the dilated band is
/// the wrong width, which no amount of staring at the C# settles.
#[test]
fn dilation_reaches_exactly_radius() {
    let len = 16;
    let mut map = vec![0i32; len * len];
    map[8 * len + 8] = DECOR;
    dilate(&mut map, len);

    for z in 0..len {
        for x in 0..len {
            // The seed cell itself is Decor, which the action refuses — see the next test.
            let inside = z.abs_diff(8) <= RADIUS && x.abs_diff(8) <= RADIUS && (x, z) != (8, 8);
            let marked = map[z * len + x] & CLUTTER != 0;
            assert_eq!(marked, inside, "cell ({x}, {z})");
        }
    }
}

/// The seed cell is `Decor`, so the action refuses it even though every neighbour is marked.
#[test]
fn decor_cells_never_take_clutter() {
    let len = 16;
    let mut map = vec![0i32; len * len];
    map[8 * len + 8] = DECOR;
    dilate(&mut map, len);
    assert_eq!(map[8 * len + 8], DECOR);
}

/// The column pass reads the row pass's output, so one seed grows a 7x7 box rather than a plus.
/// Corner (5, 5) is only reachable through that feedback.
#[test]
fn passes_compose_into_a_box() {
    let len = 16;
    let mut map = vec![0i32; len * len];
    map[8 * len + 8] = DECOR;
    dilate(&mut map, len);
    assert_ne!(map[5 * len + 5] & CLUTTER, 0);
}
