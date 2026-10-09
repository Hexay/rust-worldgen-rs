//! `GenerateClutterTopology` — marks `Clutter` on every cell within 3 of a cell that already
//! carries `Clutter` or `Decor`, except on `Decor` cells themselves.
//!
//! One call to [`imageprocessing::dilate_2d`] with `srcmask = Clutter|Decor` and radius 3. The
//! dilation's row/column feedback is why the result is a full 7x7 box rather than a 7-wide plus;
//! that property lives on `dilate_2d`, not here.
//!
//! Carries no scene data: `Mode`/`Description` are the only fields and neither is read.

use crate::terrain::imageprocessing;
use crate::stagekit::{StageCtx, StageOut};

const DECOR: i32 = 1 << 9;
const CLUTTER: i32 = 1 << 24;
/// `16777728` — the `srcmask` the dilation maximises over.
const SEED_MASK: i32 = CLUTTER | DECOR;
const RADIUS: usize = 3;

pub(crate) fn run(ctx: &StageCtx) -> Result<StageOut, String> {
    let res = ctx.terrain.splat_res as usize;
    let mut map = ctx.input.topology.clone();
    if map.len() != res * res {
        return Err(format!("topology is {} cells, expected {}", map.len(), res * res));
    }

    imageprocessing::dilate_2d(&mut map, res, res, SEED_MASK, RADIUS, |map, first, second| {
        mark(map, first * res + second)
    });

    Ok(StageOut { topology: Some(map), ..Default::default() })
}

fn mark(map: &mut [i32], at: usize) {
    if map[at] & DECOR == 0 {
        map[at] |= CLUTTER;
    }
}

#[cfg(test)]
mod tests;
