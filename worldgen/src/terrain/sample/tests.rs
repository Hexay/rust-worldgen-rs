use super::*;

/// `disc_reach` claims the passing cells of a row are exactly `|dx| <= reach`. That is the whole
/// justification for replacing `GetTopologyRadius`'s predicated inner loop with an OR over a
/// contiguous slice, so it is checked against the literal predicate rather than argued.
///
/// The radii sweep past the values the game actually uses (3.5 m at order 115, 15 m at order 113)
/// and the fractional ones are the interesting cases: `limit` is not an integer, so the boundary
/// cell is decided by the `as f32` comparison and not by an exact square.
#[test]
fn disc_reach_selects_exactly_the_cells_the_predicate_accepts() {
    for radius_tenths in 1..=400 {
        let limit = (radius_tenths as f32 / 10.0) * (radius_tenths as f32 / 10.0);
        for dz in -45..=45 {
            let dz2 = dz * dz;
            let reach = disc_reach(dz2, limit);
            for dx in -60..=60 {
                let passes = !(((dx * dx + dz2) as f32) > limit);
                let within = reach >= 0 && dx.abs() <= reach;
                assert_eq!(
                    passes, within,
                    "limit {limit} dz {dz} dx {dx}: predicate {passes}, reach {reach}"
                );
            }
        }
    }
}

/// `index` is spelled narrow (`normalized * res as f32`) but the C# truncates a *wide* product.
/// The two agree for every f32 exactly when `res` is a power of two, because scaling by a power of
/// two is exact in both widths — and `splat_res` is `next_pow2`, so it always is.
///
/// Four stages transcribed one spelling and three the other; this is the measurement that says
/// they are the same function rather than two answers waiting to diverge. It sweeps raw bit
/// patterns, so infinities, NaN and subnormals are covered, not just plausible coordinates.
#[test]
fn the_two_index_spellings_agree_at_power_of_two_res() {
    let wide = |normalized: f32, res: i32| {
        crate::unity::clamp_int((normalized as f64 * res as f64) as i32, 0, res - 1)
    };

    let mut bits = 0x9E3779B9u32;
    for _ in 0..2_000_000 {
        bits = bits.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let value = f32::from_bits(bits);
        for res in [512, 1024, 2048] {
            assert_eq!(index(value, res), wide(value, res), "{value:e} res {res}");
        }
    }

    // Plus the values a random sweep is unlikely to hit and a coordinate is likely to be.
    let edges = [
        0.0,
        -0.0,
        1.0,
        -1.0,
        f32::MIN_POSITIVE,
        f32::from_bits(1),
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NAN,
        f32::MAX,
        1.0 - f32::EPSILON / 2.0,
        0.999_999_94,
    ];
    for value in edges {
        for res in [512, 1024, 2048] {
            assert_eq!(index(value, res), wide(value, res), "{value:e} res {res}");
        }
    }
}

/// `Coordinate` divides by `res`, which is a power of two, so the f32 and f64 spellings are both
/// exact and equal — same argument as `index`. Five stages had each.
#[test]
fn coordinate_is_exact_at_power_of_two_res() {
    for res in [512, 1024, 2048] {
        for i in 0..res {
            let narrow = (i as f32 + 0.5) / res as f32;
            assert_eq!(coordinate(i, res).to_bits(), narrow.to_bits(), "res {res} cell {i}");
        }
    }
}

/// `Coordinate` is the cell centre, not the cell corner, and not `i / (res - 1)` as the height
/// map's bilinear sampler uses.
#[test]
fn coordinate_is_the_cell_centre() {
    assert_eq!(coordinate(0, 2048), 0.5 / 2048.0);
    assert_eq!(coordinate(2047, 2048), 2047.5 / 2048.0);
    assert_eq!(coordinate(1023, 2048), 1023.5 / 2048.0);
}

/// `Index` truncates and clamps rather than rounding, and it scales by `res`, not `res - 1`.
#[test]
fn index_truncates_and_clamps() {
    assert_eq!(index(-0.5, 1024), 0);
    assert_eq!(index(0.0, 1024), 0);
    assert_eq!(index(0.999_999_94, 1024), 1023);
    assert_eq!(index(1.0, 1024), 1023);
    assert_eq!(index(2.0, 1024), 1023);
    assert_eq!(index(0.5, 512), 256);
}

/// `Coordinate` and `Index` are inverses up to truncation — the dilation and the path sweep would
/// otherwise disagree about which cell they are looking at.
#[test]
fn coordinate_round_trips_through_index() {
    for res in [512, 1024, 2048] {
        for cell in [0, 1, 7, res / 3, res - 2, res - 1] {
            assert_eq!(index(coordinate(cell, res), res), cell, "res {res} cell {cell}");
        }
    }
}
