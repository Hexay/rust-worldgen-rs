use super::*;
use crate::terrain::Terrain;

/// The whole port rests on this: feeding a normalised coordinate through `Sampler` as if it were a
/// world coordinate has to come back unchanged, for every cell centre at every captured size. 3500
/// has no exact reciprocal of 3.5 and is the case the normY fallback exists for.
#[test]
fn the_identity_terrain_leaves_normalized_coordinates_alone() {
    for size in [1000u32, 2000, 3000, 3500, 4000, 4250, 4500, 5000, 6000] {
        let real = Terrain::new(size, crate::terrain::POSITION_Y);
        let terrain = identity_terrain(&real).unwrap();
        let sampler = Sampler {
            terrain: &terrain,
            height: &[],
            topology: &[],
            biome: &[],
            splat: &[],
            placement: None,
            slerp: slerp::Model::default(),
            wide_normals: true,
            disc: Default::default(),
        };
        for index in 0..real.splat_res {
            let norm = coordinate(index, real.splat_res);
            assert_eq!(sampler.normalize_x(norm).to_bits(), norm.to_bits(), "size {size} x {index}");
            assert_eq!(sampler.normalize_z(norm).to_bits(), norm.to_bits(), "size {size} z {index}");
        }
        assert_eq!(terrain.norm_y().to_bits(), real.norm_y().to_bits(), "size {size} normY");
        assert_eq!(terrain.splat_res, real.splat_res);
        assert_eq!(terrain.height_res, real.height_res);
    }
}

/// `Coordinate` is `((float)index + 0.5f) / (float)res` — the cell centre, not the cell corner,
/// and not `res - 1` as the height map's bilinear sampler uses.
#[test]
fn coordinate_is_the_cell_centre() {
    assert_eq!(coordinate(0, 512), 0.5 / 512.0);
    assert_eq!(coordinate(511, 512), 511.5 / 512.0);
    assert_eq!(coordinate(1023, 2048), 1023.5 / 2048.0);
}

/// Only `CLIFF` and `CLIFF_SIDE` are in `srcmask`; every other topology bit is invisible to it,
/// and `CLIFF_SIDE` seeds the dilation as readily as `CLIFF` does — which is what makes the column
/// pass grow the row pass's output.
#[test]
fn only_the_cliff_bits_seed_the_dilation() {
    let side_bits = |seed: i32| {
        let mut row = vec![0i32, seed, 0];
        imageprocessing::dilate_2d(&mut row, 1, 3, DILATE_MASK, DILATE_RADIUS, |map, _, at| {
            mark(map, at)
        });
        row.iter().map(|cell| cell & CLIFF_SIDE != 0).collect::<Vec<_>>()
    };
    assert_eq!(side_bits(FILTER), vec![false; 3]);
    assert_eq!(side_bits(CLIFF_SIDE), vec![true; 3]);
    // The seed cell itself is CLIFF, so `mark` refuses it; its two neighbours take CLIFF_SIDE.
    assert_eq!(side_bits(CLIFF), vec![true, false, true]);
}

/// The action never overwrites a cliff, and the column pass sees what the row pass wrote — which
/// is how a single cliff cell ends up marking a diagonal neighbour two steps away.
#[test]
fn the_column_pass_dilates_the_row_pass_output() {
    let res = 5usize;
    let mut map = vec![0i32; res * res];
    map[2 * res + 2] = CLIFF;
    dilate(&mut map, res);

    // Row then column composes to the 3x3 square, not the plus the two radius-1 passes suggest.
    assert_eq!(map[2 * res + 2], CLIFF, "the cliff itself is never marked");
    assert_eq!(map[2 * res + 1], CLIFF_SIDE);
    assert_eq!(map[res + 1], CLIFF_SIDE, "diagonal, only reachable through the row pass");
    assert_eq!(map[2], 0, "two rows away is outside both windows");
    assert_eq!(map[3 * res + 3], CLIFF_SIDE);
}
