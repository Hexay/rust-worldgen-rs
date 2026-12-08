//! The per-iteration job chain: one function per Burst job, in schedule order.
//!
//! Each pass decides only how its `kernels` counterpart is chunked across `par` — never what it
//! computes. Reading this file top to bottom is reading the job chain the C# schedules.

use crate::math::mathx::Trig;
use crate::runtime::par::Par;

use super::kernels::{
    adjust_water_by_flux, calculate_angles, erode_and_deposit, output_flux, transport_sediment,
};
use super::{Input, Quirks};

/// The scalars every pass needs, bundled so each pass signature lists only the arrays it touches —
/// which is where `par`'s "writes its own index, reads only what it does not write" claim is
/// checkable at a glance.
pub(super) struct Sim {
    pub(super) res: usize,
    pub(super) cell_area: f32,
    pub(super) inv_cell_area: f32,
    pub(super) norm_y: f32,
    pub(super) ocean_level: f32,
    trig: Trig,
    quirks: Quirks,
    pub(super) par: Par,
}

impl Sim {
    pub(super) fn new(input: &Input, res: usize) -> Sim {
        // Written as in the C#: ((size.x / res) * size.z) / res, not size.x * size.z / res². Managed, so
        // it evaluates wide and narrows once at the store — f32 steps are an ulp out at 3000, 3500 and 4000.
        let (x, z, r) = (input.terrain.extent.x as f64, input.terrain.extent.z as f64, res as f64);
        let cell_area = (x / r * z / r) as f32;
        Sim {
            res,
            cell_area,
            inv_cell_area: 1.0 / cell_area,
            norm_y: input.terrain.norm_y(),
            ocean_level: input.ocean_level,
            trig: input.trig,
            quirks: input.quirks,
            par: input.par,
        }
    }
}

/// The columns of row `z` the kernels run over. `None` is the whole row, which is what a production
/// run passes; `Some` is the deep-ocean freeze of docs/perf/PERF-EROSION.md §18.
///
/// Splitting a row is chunking and not arithmetic — every kernel here takes an absolute `base` and
/// writes only its own index — so a narrowed run changes which cells are computed and never what a
/// computed cell computes.
fn columns(active: Option<&[(u32, u32)]>, z: usize, res: usize) -> (usize, usize) {
    match active {
        Some(rows) => (rows[z].0 as usize, rows[z].1 as usize),
        None => (0, res),
    }
}

/// Work-balanced bands when a mask narrows the rows, `par`'s even split when it does not.
///
/// With no mask the two agree by construction — `Par::bands` is derived from the same `chunk_len`
/// the `map*` calls use — so taking this path always is what makes "the edge pre-pass and the
/// fan-out cut in the same places" structural rather than a coincidence between two call sites.
pub(super) fn bands_for(sim: &Sim, columns: Option<&[(u32, u32)]>, len: usize) -> Vec<(usize, usize)> {
    match columns {
        Some(rows) => {
            let weights: Vec<u64> =
                rows.iter().map(|&(lo, hi)| u64::from(hi.saturating_sub(lo))).collect();
            sim.par.weighted_bands(&weights, sim.res)
        }
        None => sim.par.bands(len, sim.res),
    }
}

/// The whole interior of one iteration — `flux`, `adjust water`, `angles`, `erode` — in a single
/// row-aligned sweep. docs/perf/PERF-EROSION.md §10 and §12C.
///
/// Each fusion pays for a different read. `adjust water` reads back the flux row the same worker
/// just wrote (268 MB an iteration). `erode` reads back the water and velocity rows `adjust water`
/// just wrote (201 MB). `angles` never materialises its map at all — one row of scratch per worker
/// instead of 64 MB. All three come out of L2 rather than DRAM.
///
/// **Two arrays stay full maps.** `flux` is an accumulator — `output_flux` opens each cell with the
/// value it wrote last iteration — and `velocity` is the same shape of thing, so neither can
/// collapse to scratch the way the angle map does. Only their reads move into cache; the writes
/// still reach DRAM.
///
/// **Why it moves no bits.** Four orderings have to hold, and all are structural rather than lucky:
///
/// - Every flux cell is computed exactly once. The pre-pass takes the first and last row of each
///   band; the sweep takes the strict interior. Computing one twice would apply the accumulation
///   twice, which is the one way this could silently corrupt.
/// - Every flux row is computed from pre-adjust water. Within a band the loop runs one row ahead:
///   flux row `z+1` reads water rows `z .. z+2` and is computed before `adjust` writes water row
///   `z` — and before `erode` writes it, which happens later in the same step. Across a band edge
///   the pre-pass runs before the barrier, when no water has been touched.
/// - `erode` row `z` reads water and velocity at its own index only, both written by `adjust` row
///   `z` one call earlier. That is the same value the unfused pass read a barrier later, because
///   nothing between them touched row `z`.
/// - `angles` row `z` reads `height` rows `z-1` and `z+1`, and nothing in the sweep writes `height`
///   — `erode` writes `height_dst`. So the angle of a row is the same value whenever it is taken.
///
/// Given those, each cell sees the same inputs as the four unfused passes and the arithmetic is
/// untouched — only when it happens, and which cache it happens out of.
///
/// `materialise` writes each angle row back to the full map, for the trace and for
/// `GenerateErosionSplat`. It is the only reason that array still exists in those modes.
#[allow(clippy::too_many_arguments)]
pub(super) fn flux_to_erode_sweep(
    sim: &Sim,
    flux: &mut [[f32; 4]],
    water: &mut [f32],
    velocity: &mut [[f32; 2]],
    sediment: &mut [f32],
    height_dst: &mut [f32],
    min_height: &[f32],
    height: &[f32],
    materialise: Option<&mut [f32]>,
    active: Option<&[(u32, u32)]>,
) {
    let res = sim.res;
    let bands = bands_for(sim, active, velocity.len());

    // The rows each band's neighbours read across the edge. Deduped because a one-row band would
    // otherwise name the same row as both its first and its last, and compute it twice.
    let mut edges: Vec<usize> = bands
        .iter()
        .flat_map(|&(start, n)| [start / res, (start + n) / res - 1])
        .collect();
    edges.sort_unstable();
    edges.dedup();

    // Before the barrier, so every one of these reads water no pass has touched this iteration.
    sim.par.scatter(flux, &edges, |flux, rows| {
        for &z in rows {
            let (lo, hi) = columns(active, z, res);
            if lo >= hi {
                continue;
            }
            let base = z * res + lo;
            // SAFETY: `edges` is deduped, so each row is one worker's and no two parts overlap.
            let part = unsafe { flux.row(base, hi - lo) };
            output_flux(base, part, height, &*water, res, sim.cell_area, sim.quirks);
        }
    });

    // Both kernels index these absolutely, and each worker writes rows of them while reading a
    // neighbourhood — so both go through `Shared`: rows for the writes, a `view` for the reads. No
    // read reaches a row that is live anywhere: a band's interior rows are read only by its own
    // worker, between its writes, and its two edge rows were written by the pre-pass above and are
    // not written again in this sweep.
    let fluxes = crate::runtime::par::Shared::new(flux);
    let waters = crate::runtime::par::Shared::new(water);
    let out = materialise.map(crate::runtime::par::Shared::new);
    sim.par.map3_bands(&bands, velocity, sediment, height_dst, |base, velocity, sediment, height_dst| {
        debug_assert_eq!(velocity.len() % res, 0, "chunk is not whole rows");
        let (first, rows) = (base / res, velocity.len() / res);
        // Rows 0 and res-1, and columns 0 and res-1, are never written by `calculate_angles`; the
        // unfused code leaves them at the zero the map was allocated with, so the scratch has to
        // present the same zeros rather than the previous row's values.
        let mut scratch = vec![0f32; res];
        for row in 0..rows {
            let z = first + row;
            let span = row * res..(row + 1) * res;

            // Strictly interior: `first` and `first + rows - 1` came from the pre-pass. Every row
            // this reads (`ahead - 1 ..= ahead + 1`) is therefore inside the band, so the fused
            // loop never reads a neighbour's water at all.
            let ahead = z + 1;
            if ahead > first && ahead < first + rows - 1 {
                let (lo, hi) = columns(active, ahead, res);
                if lo < hi {
                    // SAFETY: row `ahead` is strictly inside this worker's band, so no other row overlaps it.
                    let part = unsafe { fluxes.row(ahead * res + lo, hi - lo) };
                    // SAFETY: `output_flux` reads water rows `ahead - 1 ..= ahead + 1`, all inside this
                    // band, and this worker holds no water row during the call.
                    let around = unsafe { waters.view() };
                    output_flux(ahead * res + lo, part, height, around, res, sim.cell_area, sim.quirks);
                }
            }

            let (lo, hi) = columns(active, z, res);
            // A materialising run publishes the whole row, so it cannot narrow; `erode` reads only
            // `scratch[lo..hi]`, so a fused one need not compute more than that.
            let angles = if out.is_some() { (0, res) } else { (lo, hi) };
            if z == 0 || z >= res - 1 {
                scratch.fill(0.0);
            } else if angles.0 < angles.1 {
                calculate_angles(z * res, &mut scratch, height, res, sim.norm_y, sim.trig, angles);
            }

            if lo < hi {
                let cells = span.start + lo..span.start + hi;
                adjust_water_by_flux(
                    z * res + lo,
                    // SAFETY: row `z` is this worker's own, and its water view was last read in `output_flux`.
                    unsafe { waters.row(z * res + lo, hi - lo) },
                    &mut velocity[cells.clone()],
                    // SAFETY: reads flux rows `z - 1 ..= z + 1`. Those in this band are not live — the
                    // `part` above ended with `output_flux`; one outside it is a neighbour's edge row,
                    // which the pre-pass wrote and no sweep writes.
                    unsafe { fluxes.view() },
                    res,
                    sim.inv_cell_area,
                    sim.quirks,
                );
                erode_and_deposit(
                    z * res + lo,
                    &mut sediment[cells.clone()],
                    &mut height_dst[cells.clone()],
                    // SAFETY: this worker's own row; the `row` `adjust_water_by_flux` took ended with that call.
                    unsafe { waters.row(z * res + lo, hi - lo) },
                    min_height,
                    height,
                    &velocity[cells],
                    &scratch[lo..hi],
                    sim.trig,
                );
            }

            if let Some(out) = &out {
                // Each worker owns whole rows, so no two workers write the same range.
                // SAFETY: disjoint per the line above; `out` is never read through a view.
                unsafe { out.row(z * res, res) }.copy_from_slice(&scratch);
            }
        }
        // `erode_block` streams `height_dst`; nothing in this sweep reads it back, so one fence per
        // chunk before the barrier is what the next pass needs.
        #[cfg(target_arch = "x86_64")]
        super::simd::publish_streams();
    });
}

/// `transport` reads the pre-pass sediment and `erode` wrote into `height_dst`, so the C# stages
/// both through a copy. The port swaps the buffers instead.
///
/// The swap is exact because each stale buffer is fully overwritten before it is next read:
/// `erode_and_deposit` writes `height_dst_part[local]` and `sediment_part[local]` on every index
/// with no early-out, and `transport_sediment` writes every index of its run. So the array a swap
/// leaves holding last iteration's values is written end to end before anything reads it, and no
/// arithmetic moves — only which allocation each name points at.
pub(super) fn copy_back(
    sediment_copy: &mut Vec<f32>,
    sediment: &mut Vec<f32>,
    height: &mut Vec<f32>,
    height_dst: &mut Vec<f32>,
) {
    std::mem::swap(sediment_copy, sediment);
    std::mem::swap(height, height_dst);
}

pub(super) fn transport_pass(
    sim: &Sim,
    sediment: &mut [f32],
    source: &[f32],
    v: &[[f32; 2]],
    active: Option<&[(u32, u32)]>,
) {
    // A frozen cell's velocity is the zero it was allocated with, so it would gather from its own
    // index and write back the sediment already there. Skipping it is an identity, not an
    // approximation — unlike the sweep, this one needs no argument about the ocean at all.
    let Some(active) = active else {
        return sim.par.map1(sediment, 1, |base, part| {
            transport_sediment(base, part, source, v, sim.res);
            // `transport_run` streams `sediment`. See `flux_to_erode_sweep`.
            #[cfg(target_arch = "x86_64")]
            super::simd::publish_streams();
        });
    };

    let res = sim.res;
    let bands = bands_for(sim, Some(active), sediment.len());
    sim.par.map1_bands(&bands, sediment, |base, part| {
        let first = base / res;
        for (row, cells) in part.chunks_mut(res).enumerate() {
            let (lo, hi) = columns(Some(active), first + row, res);
            if lo < hi {
                transport_sediment((first + row) * res + lo, &mut cells[lo..hi], source, v, res);
            }
        }
        #[cfg(target_arch = "x86_64")]
        super::simd::publish_streams();
    });
}
