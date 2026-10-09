//! `MarkRoadside`/`MarkRailside`/`MarkRiverside` — the `Dilate2D` delegate every path topology
//! stage ends with. The three differ only in the source mask and the side bit.

use crate::terrain::imageprocessing;
use crate::terrain::sample::{coordinate, Sampler};
use crate::unity::UP;

/// `TerrainTopology.Cliff`.
pub(crate) const CLIFF: i32 = 1 << 1;
/// `0x31` — `Field | Beach | Forest`, the only cells a side marker will touch.
pub(crate) const MARKABLE: i32 = (1 << 0) | (1 << 4) | (1 << 5);
pub(crate) const DILATE_RADIUS: usize = 6;
const CLIFF_SLOPE: f32 = 40.0;

/// `ImageProcessing.Dilate2D(map, res, res, srcmask, 6, Mark*side)`.
///
/// Rows first, then columns, and the column pass reads the side bit the row pass just wrote —
/// `srcmask` contains it. The delegate's first index is the memory *row* (z), yet the game hands it
/// to `Coordinate` as x: the slope is sampled with the axes swapped, transcribed as written.
pub(crate) fn dilate_and_mark(sampler: &Sampler, topology: &mut [i32], res: i32, srcmask: i32, side: i32) {
    // The slope depends on nothing the delegate writes and is asked up to four times per cell.
    let mut steep = vec![0i8; (res * res) as usize];

    let act = |map: &mut [i32], x: usize, y: usize| {
        let (x, y) = (x as i32, y as i32);
        let index = (x * res + y) as usize;
        if map[index] & MARKABLE != 0 {
            map[index] |= side;
        }
        if steep[index] == 0 {
            let slope = UP.angle(sampler.get_normal_norm(coordinate(x, res), coordinate(y, res)));
            steep[index] = if slope > CLIFF_SLOPE { 1 } else { -1 };
        }
        if steep[index] == 1 {
            map[index] |= CLIFF;
        }
    };

    let res = res as usize;
    imageprocessing::dilate_2d(topology, res, res, srcmask, DILATE_RADIUS, act);
}

#[cfg(test)]
mod tests;
