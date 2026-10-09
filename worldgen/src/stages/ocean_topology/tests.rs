use super::*;

/// `Coordinate` is a cell centre, so the first and last samples sit half a cell inside the map.
#[test]
fn coordinate_is_the_cell_centre() {
    assert_eq!(coordinate(0, 2048), 0.5 / 2048.0);
    assert_eq!(coordinate(2047, 2048), 2047.5 / 2048.0);
}

#[test]
fn short2float_matches_bitutility() {
    assert_eq!(short2float(0), 0.0);
    assert_eq!(short2float(32767), 32767.0 * 3.051944E-05);
}

/// The far edge suppresses the neighbour step instead of clamping, so the last row samples itself
/// twice and a corner query returns that corner exactly.
#[test]
fn height01_at_the_far_edge_reads_one_cell() {
    let data = [0i16, 1000, 2000, 3000];
    assert_eq!(get_height01(&data, 2, 1.0, 1.0), short2float(3000));
    assert_eq!(get_height01(&data, 2, 0.0, 0.0), short2float(0));
}
