//! One path's stores, computed off the frozen `src` and replayed in step order.
//!
//! Inside a `Push` every read is of `src` and every store is a plain overwrite of `dst`, so a cell's
//! final value is its last store in (step, raster) order and no store depends on another. The steps
//! can therefore be rasterised concurrently as long as their stores are replayed in that order —
//! which the blocks here keep: block `k` holds a contiguous run of steps, and the caller applies the
//! blocks first to last.

use crate::runtime::par::Par;

/// A cell index and the short `SetHeight` leaves there.
pub(crate) type Write = (u32, i16);

/// A path shorter than this is rasterised inline: its work is less than a pool wake.
const INLINE_STEPS: usize = 200;

/// `body`'s stores for every step, as blocks in step order.
pub(crate) fn step_writes<S: Sync>(
    par: &Par,
    steps: &[S],
    body: impl Fn(&S, &mut Vec<Write>) + Send + Sync,
) -> Vec<Vec<Write>> {
    let workers = if steps.len() < INLINE_STEPS { 1 } else { par.threads() };
    let block = steps.len().div_ceil(workers).max(1);
    let mut blocks: Vec<Vec<Write>> = vec![Vec::new(); steps.len().div_ceil(block)];
    let fill = |first: usize, part: &mut [Vec<Write>]| {
        for (k, out) in part.iter_mut().enumerate() {
            for step in steps[(first + k) * block..].iter().take(block) {
                body(step, out);
            }
        }
    };
    if workers == 1 {
        fill(0, &mut blocks);
    } else {
        par.map1(&mut blocks, 1, fill);
    }
    blocks
}
