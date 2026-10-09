//! `evaporate` at the end of one iteration, `fill_ocean` and `rain` at the start of the next, as one
//! walk over each row.
//!
//! Exact: all three are radius 0 and nothing between them touches `water` — the iteration ends at
//! `evaporate` and the next opens with `fill_ocean`. Per cell the operations and their order are
//! unchanged: a wet land cell is evaporated, then rained on; an ocean cell's value is overwritten by
//! `ocean_level - height` and rained on only if it is wet, which is what `fill_ocean` followed by
//! `rain` stores. `height` is already the next iteration's, since `copy_back` has run.
//!
//! PERF-EROSION §9 rejected folding `fill_ocean` into `rain` because a per-cell ocean test cost
//! `rain` its vectorisation. Here the ocean cells are row runs written after the row's plain loop,
//! so no hot loop carries a branch.

use super::passes::{bands_for, Sim};
use super::{DT, EVAPORATION_RATE, WATER_FILL_RATE};

/// The ocean list as per-row runs of consecutive columns.
pub(super) struct OceanRuns {
    /// `spans[rows[z]..rows[z + 1]]` are row `z`'s runs, as `[x0, x1)`.
    rows: Vec<u32>,
    spans: Vec<(u32, u32)>,
}

impl OceanRuns {
    /// From the ascending index list `prepare_height` builds.
    pub(super) fn new(ocean: &[u32], res: usize) -> OceanRuns {
        let mut rows = vec![0u32; res + 1];
        let mut spans: Vec<(u32, u32)> = Vec::new();
        let mut row = 0usize;
        let mut last: Option<u32> = None;
        for &i in ocean {
            let (z, x) = (i as usize / res, (i as usize % res) as u32);
            while row < z {
                row += 1;
                rows[row] = spans.len() as u32;
            }
            match spans.last_mut() {
                Some(run) if row == z && last == Some(i.wrapping_sub(1)) && run.1 == x => run.1 = x + 1,
                _ => spans.push((x, x + 1)),
            }
            last = Some(i);
        }
        while row < res {
            row += 1;
            rows[row] = spans.len() as u32;
        }
        OceanRuns { rows, spans }
    }

    fn row(&self, z: usize) -> &[(u32, u32)] {
        &self.spans[self.rows[z] as usize..self.rows[z + 1] as usize]
    }
}

/// Scattered writes, so the ocean index LIST is chunked rather than the water map.
///
/// Fusing this into `rain` to stream the water map once instead of twice was tried and **rejected**
/// — see docs/perf/PERF-EROSION.md §9. The merged loop needs a data-dependent branch per cell to test the
/// ocean list, which costs `rain` its autovectorisation, and that is worth about what the saved
/// stream is worth.
pub(super) fn fill_ocean(sim: &Sim, water: &mut [f32], ocean: &[u32], height: &[f32]) {
    sim.par.scatter(water, ocean, |water, part| {
        for &i in part {
            let i = i as usize;
            // SAFETY: `ocean` lists each cell at most once (`scatter`'s doc), so no other `cell` overlaps.
            *unsafe { water.cell(i) } = sim.ocean_level - height[i];
        }
    });
}

pub(super) fn rain(sim: &Sim, water: &mut [f32], wet: Option<&[(u32, u32)]>) {
    rows_of(sim, water, wet, |part| {
        for w in part.iter_mut() {
            *w += WATER_FILL_RATE * DT;
        }
    });
}

/// A whole-map `map1` over `water`, or the same loop over only the columns a live cell can read.
///
/// The water outside `wet` is stale rather than wrong: nothing reads it, and it is not returned.
/// That is the same argument the sweep's freeze rests on, one array further out.
fn rows_of(
    sim: &Sim,
    water: &mut [f32],
    wet: Option<&[(u32, u32)]>,
    body: impl Fn(&mut [f32]) + Send + Sync,
) {
    let Some(wet) = wet else {
        return sim.par.map1(water, 1, |_, part| body(part));
    };
    let res = sim.res;
    let bands = bands_for(sim, Some(wet), water.len());
    sim.par.map1_bands(&bands, water, |base, part| {
        let first = base / res;
        for (row, cells) in part.chunks_mut(res).enumerate() {
            let (lo, hi) = (wet[first + row].0 as usize, wet[first + row].1 as usize);
            if lo < hi {
                body(&mut cells[lo..hi]);
            }
        }
    });
}

/// Folding this into `transport` — they write different maps and neither reads what the other
/// writes, so it is exact — was tried and **rejected**: measured 3% the wrong way. See
/// docs/perf/PERF-EROSION.md §9.
pub(super) fn evaporate(sim: &Sim, water: &mut [f32], wet: Option<&[(u32, u32)]>) {
    rows_of(sim, water, wet, |part| {
        for w in part.iter_mut() {
            *w *= 1.0 - EVAPORATION_RATE * DT;
        }
    });
}

/// `evaporate` (when `evaporate`), then `fill_ocean` and `rain` (when `refill`) over each row.
pub(super) fn turnover(
    sim: &Sim,
    water: &mut [f32],
    height: &[f32],
    ocean: &OceanRuns,
    wet: Option<&[(u32, u32)]>,
    evaporate: bool,
    refill: bool,
) {
    let res = sim.res;
    let level = sim.ocean_level;
    let bands = bands_for(sim, wet, water.len());
    sim.par.map1_bands(&bands, water, |base, part| {
        let first = base / res;
        for (row, cells) in part.chunks_mut(res).enumerate() {
            let z = first + row;
            let (lo, hi) = wet.map_or((0, res), |wet| (wet[z].0 as usize, wet[z].1 as usize));
            if lo < hi {
                let live = &mut cells[lo..hi];
                match (evaporate, refill) {
                    (true, true) => {
                        for w in live.iter_mut() {
                            *w *= 1.0 - EVAPORATION_RATE * DT;
                            *w += WATER_FILL_RATE * DT;
                        }
                    }
                    (true, false) => {
                        for w in live.iter_mut() {
                            *w *= 1.0 - EVAPORATION_RATE * DT;
                        }
                    }
                    (false, true) => {
                        for w in live.iter_mut() {
                            *w += WATER_FILL_RATE * DT;
                        }
                    }
                    (false, false) => {}
                }
            }
            if !refill {
                continue;
            }
            let heights = &height[z * res..(z + 1) * res];
            for &(x0, x1) in ocean.row(z) {
                for x in x0 as usize..x1 as usize {
                    let mut w = level - heights[x];
                    if (lo..hi).contains(&x) {
                        w += WATER_FILL_RATE * DT;
                    }
                    cells[x] = w;
                }
            }
        }
    });
}
