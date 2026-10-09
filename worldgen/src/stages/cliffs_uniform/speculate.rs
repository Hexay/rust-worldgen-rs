//! The walk with its searches run ahead, in parallel, against the maps as a batch found them.
//!
//! Sites are drawn a batch at a time (the draws read no map), every site's pivot and the searches
//! of the prefabs the walk is likely to visit are computed against `&Context`, and then
//! [`Walk::visit`] consumes them in site order. An entry stays valid across placements because,
//! under [`super::safety`], a placement's only write a search can see is a footprint fill, and the
//! walk recomputes any entry whose read box a fill since its batch began overlaps. A placement no
//! longer throws the work away — which is what made the per-row speculation in
//! `fan-out-granularity` lose.

use crate::runtime::par::Par;
use crate::terrain::context::Context;

use super::search::{Entry, Searcher, Site};
use super::walk::{draw, Cached, Grid, Walk};

/// Sites drawn ahead per fan-out; below the inline sizes a pool wake costs more than the work.
const BATCH: usize = 32768;
const INLINE_SITES: usize = 2048;
const INLINE_SEARCHES: usize = 16;

pub(super) fn run(walk: &mut Walk, context: &mut Context, grid: Grid, seed: &mut u32, dither: f32, par: Par) {
    let mut grid = grid.peekable();
    let mut sites: Vec<Site> = Vec::with_capacity(BATCH);
    while grid.peek().is_some() {
        sites.clear();
        sites.extend(grid.by_ref().take(BATCH).map(|point| draw(context, seed, dither, point)));
        let mut ahead = ahead(walk.searcher, context, &walk.order, &sites, par);
        let mut filled = Vec::new();
        for (site, entries) in sites.iter().zip(&mut ahead) {
            let cached = Cached { entries, filled: &filled };
            if let Some(rect) = walk.visit(context, site, Some(cached)) {
                filled.push(rect);
            }
        }
    }
}

/// Per site, the entries the walk will probably consume: the batch-start order's prefabs up to the
/// first that would place on these maps. Empty where the pivot rejects.
fn ahead(searcher: &Searcher, context: &Context, order: &[usize], sites: &[Site], par: Par) -> Vec<Vec<(usize, Entry)>> {
    let pivot_par = if sites.len() < INLINE_SITES { Par::new(1) } else { par };
    let mut passes = vec![false; sites.len()];
    pivot_par.map1(&mut passes, 1, |start, part| {
        let sampler = searcher.sampler(context);
        for (k, pass) in part.iter_mut().enumerate() {
            *pass = searcher.pivot_passes(&sampler, &sites[start + k]);
        }
    });

    let passers: Vec<usize> = (0..sites.len()).filter(|&i| passes[i]).collect();
    let search_par = if passers.len() < INLINE_SEARCHES { Par::new(1) } else { par };
    let mut found: Vec<Vec<(usize, Entry)>> = vec![Vec::new(); passers.len()];
    search_par.map1(&mut found, 1, |start, part| {
        let sampler = searcher.sampler(context);
        let mut hints = vec![[0usize; 2]; searcher.prefabs.len()];
        for (k, slot) in part.iter_mut().enumerate() {
            let site = &sites[passers[start + k]];
            for &index in order {
                let entry = searcher.search(&sampler, index, site, &mut hints[index]);
                slot.push((index, entry));
                if entry.best.is_some_and(|best| searcher.footprint_passes(context, index, best)) {
                    break;
                }
            }
        }
    });

    let mut ahead = vec![Vec::new(); sites.len()];
    for (at, entries) in passers.into_iter().zip(found) {
        ahead[at] = entries;
    }
    ahead
}
