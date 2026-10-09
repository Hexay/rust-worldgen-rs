//! `GenerateErosionSplat` — paints stones, gravel and dirt into the gullies erosion carved.
//!
//! The stage is `PaintSplatJob`, a Burst `IJobFor` scheduled without a batch size, so it runs
//! `Execute(0..res*res)` **sequentially** on the height-map grid. That order is load-bearing: many
//! height cells share one splat cell, and `AddSplat` reads the splat map it writes.
//!
//! ## Its input is not its own boundary
//!
//! `HeightMapDelta` is `GenerateErosion.splatPaintingData`, produced 124 orders earlier and held in
//! a static. It is pre-erosion minus post-erosion *float* metres, and the intervening snapshots only
//! hold quantised `i16` — one short step is 0.03 m, three decades above the deltas that matter — so
//! it cannot be recovered by differencing two snapshots. The port re-runs [`crate::stages::erosion`]
//! from the `GenerateErosion-in` snapshot of the same trace, which is why [`StageCtx::trace`] exists.
//!
//! `AngleMap` is the same array erosion left behind, overwritten in place for `1..res-1` in both
//! axes by `TerrainMeta.HeightMap.GetSlope(x, z)` — Mono, degrees — over the *current* height map.
//! The four edges keep erosion's radians (never written at all, in fact: see [`erosion::Output`](crate::stages::erosion::Output)),
//! and every one of them fails the `< 3` degree test, so no edge cell ever paints.
//!
//! ## Splat normalisation
//!
//! `AddSplat` is not "add d to channel c". It reads the channel's **quantised** weight back out of
//! the byte map, saturates `weight + d`, and rescales all eight channels by `(1 - new) / (1 - old)`
//! so they still sum to one — then re-quantises every one of them. Two consequences worth knowing:
//! a cell already at 1.0 in the target channel is skipped entirely, and repeated small `d` values
//! at the same cell do not accumulate in float, because each round trips through `Float2Byte`.
//!
//! `BitUtility.Float2Byte` masks the low byte of the float's *bit pattern* to zero before scaling,
//! which throws away eight mantissa bits. Between that and the 8-bit output, a one-ulp difference
//! in `math.pow` is invisible here — the arithmetic that has to be exact is the delta, not the
//! curve shaping.

mod products;
mod splat;

use crate::math::mathx;
use crate::terrain::sample;
use crate::unity::slerp;
use crate::stagekit::{StageCtx, StageOut};
use crate::terrain::SPLAT_CHANNELS;
use crate::unity::UP;

use products::erosion_products;
use splat::{add_splat, get_splat_norm, pow, splat_index};

/// `0xB4990` — Beach, Ocean, Oceanside, Road, River, Lake, Lakeside, Rail. Any of these anywhere
/// under the cell and the stage leaves it alone.
const TOPOLOGY_BLOCK: i32 = 0xB4990;
const CLIFF: i32 = 1 << 1;
/// The `Cliff` test looks 8 m out; every other test is a single cell.
const CLIFF_RADIUS: f32 = 8.0;
const MIN_SLOPE_DEGREES: f32 = 3.0;
/// `3.5762787E-07` — 2^-21, the concavity below which the cell is treated as flat.
const MIN_CONCAVITY: f32 = 3.5762787E-07;

const DIRT: usize = 0;
const SNOW: i32 = 2;
const SAND: i32 = 4;
const STONES: usize = 6;
const GRAVEL: usize = 7;

pub(crate) fn run(ctx: &StageCtx) -> Result<StageOut, String> {
    let res = ctx.terrain.height_res as usize;
    let splat_res = ctx.terrain.splat_res as usize;
    if ctx.input.height.len() != res * res {
        return Err(format!("height is {} cells, expected {}", ctx.input.height.len(), res * res));
    }
    if ctx.input.splat.len() != SPLAT_CHANNELS * splat_res * splat_res {
        return Err(format!(
            "splat is {} bytes, expected {}",
            ctx.input.splat.len(),
            SPLAT_CHANNELS * splat_res * splat_res
        ));
    }

    let (delta, mut angle) = erosion_products(ctx, res)?;

    // Row-aligned chunks. Each cell writes only its own `angle` entry and reads only the height
    // map, which nothing here writes — so the split changes no arithmetic. The edge rows and
    // columns keep whatever erosion left, exactly as the serial loop's `1..res - 1` bounds did.
    ctx.profile.time_over("angles", (res * res) as u64, || {
        ctx.par.map1(&mut angle, res, |base, part| {
            // Per worker: `Sampler` carries a disc cache and is `!Sync`. Eight references, so this
            // costs nothing — see the field's note in `sample`.
            let sampler = ctx.input.sampler(slerp::Model::default(), true);
            let first_row = base / res;
            for (local_row, row) in part.chunks_mut(res).enumerate() {
                let z = first_row + local_row;
                if z == 0 || z >= res - 1 {
                    continue;
                }
                for x in 1..res - 1 {
                    row[x] = UP.angle(sampler.cell_normal(x as i32, z as i32));
                }
            }
        })
    });

    let mut splat = ctx.input.splat.clone();
    // The apply is not chunked, and cannot be: `add_splat` accumulates into a splat cell that several height
    // cells share (height res 4097 against splat res 2048), so the writes are neither per-index nor
    // order-independent — float addition is not associative.
    // The 8 m disc query walks ~37 topology cells, 16.8 M times. Its answer depends on `norm_x`
    // only through the three column indices the walk derives from it, and the height map is twice
    // the topology map's resolution, so consecutive `x` land on the same three columns about half
    // the time. `columns` is that key, precomputed per `x`; when it repeats the previous answer is
    // reused. Same function, same arguments, same result — memoisation, not an approximation.
    let side_res = ctx.terrain.splat_res;
    let cliff_extent = ctx.terrain.one_over_size_x() * CLIFF_RADIUS;
    // `(i as f32 - 0.5) / res as f32` takes only `res` distinct values, so it is tabulated once and
    // indexed by `x`; `norm_z` is the same expression and reads the same table.
    let norms: Vec<f32> = (0..res).map(|i| (i as f32 - 0.5) / res as f32).collect();
    let columns: Vec<[i32; 3]> = (0..res)
        .map(|x| {
            let norm_x = norms[x];
            [
                sample::index(norm_x - cliff_extent, side_res),
                sample::index(norm_x, side_res),
                sample::index(norm_x + cliff_extent, side_res),
            ]
        })
        .collect();

    // The gates read `angle`, `delta` and the topology map, none of which the apply writes, so they
    // run row-parallel ahead of it; each row keeps its survivors in `x` order and the apply replays
    // the rows in `z` order — the write sequence the serial loop had. The curve shaping is a pure
    // function of the gated values, so it rides the same pass — see [`Paint`].
    let mut survivors: Vec<Vec<Paint>> = vec![Vec::new(); res];
    ctx.profile.time_over("splat gates", (res * res) as u64, || {
        ctx.par.map1(&mut survivors, 1, |first_row, part| {
            let sampler = ctx.input.sampler(slerp::Model::default(), true);
            for (local, row) in part.iter_mut().enumerate() {
                let z = first_row + local;
                *row = gate_row(&sampler, &angle, &delta, &norms, &columns, res, z);
            }
        })
    });

    if ctx.profile.enabled() {
        let painted: usize = survivors.iter().map(Vec::len).sum();
        crate::say!("  splat survivors {painted} of {} cells", res * res);
    }

    ctx.profile.time_over("splat accumulate", (res * res) as u64, || {
        for (z, row) in survivors.iter().enumerate() {
            let norm_z = norms[z];
            let sz = splat_index(norm_z, splat_res);
            for paint in row {
                let norm_x = norms[paint.x as usize];
                let sx = splat_index(norm_x, splat_res);
                let snow = get_splat_norm(&splat, splat_res, norm_x, norm_z, SNOW);
                let sand = get_splat_norm(&splat, splat_res, norm_x, norm_z, SAND);

                if snow > 0.25 || sand > 0.25 {
                    add_splat(&mut splat, splat_res, sx, sz, STONES, paint.stones);
                    add_splat(&mut splat, splat_res, sx, sz, GRAVEL, paint.gravel_cold);
                } else {
                    add_splat(&mut splat, splat_res, sx, sz, DIRT, paint.dirt);
                    add_splat(&mut splat, splat_res, sx, sz, STONES, paint.stones);
                    add_splat(&mut splat, splat_res, sx, sz, GRAVEL, paint.gravel);
                }
            }
        }
    });

    Ok(StageOut { splat: Some(splat), ..Default::default() })
}

/// One surviving cell's `AddSplat` amounts for both of `Execute`'s branches. Which branch runs
/// depends on the splat map the apply is writing, so both are shaped here and the apply picks.
#[derive(Clone)]
struct Paint {
    x: u32,
    /// `pow(concavity, 0.8) * pow(gradient, 2)` — the same expression in both branches.
    stones: f32,
    /// Gravel under snow or sand, exponent 1.5.
    gravel_cold: f32,
    dirt: f32,
    /// Gravel elsewhere, exponent 1.4.
    gravel: f32,
}

impl Paint {
    fn shape(x: u32, concavity: f32, gradient: f32) -> Paint {
        let concavity = mathx::saturate(concavity * 3.0);
        let squared = pow(gradient, 2.0);
        Paint {
            x,
            stones: pow(concavity, 0.8) * squared,
            gravel_cold: pow(concavity, 1.5) * squared,
            dirt: pow(concavity, 4.0) * pow(gradient, 1.5),
            gravel: pow(concavity, 1.4) * squared,
        }
    }
}

/// One row's cells that pass every gate, in `x` order, with the amounts the apply adds.
fn gate_row(
    sampler: &sample::Sampler<'_>,
    angle: &[f32],
    delta: &[f32],
    norms: &[f32],
    columns: &[[i32; 3]],
    res: usize,
    z: usize,
) -> Vec<Paint> {
    let mut out = Vec::new();
    let norm_z = norms[z];
    // A new row moves the disc vertically, so the column key no longer keys it.
    let mut cached: Option<([i32; 3], i32)> = None;
    for x in 0..res {
        let index = z * res + x;
        let norm_x = norms[x];

        // Cheapest predicate first. The C# writes the slope test last, but all three are pure reads
        // and `||` rejects on any one of them, so the order is free — same cells rejected, same bits.
        // `get_topology_norm`, not the radius query at 0: at `radius = 0` the disc's bounds all
        // collapse onto the centre cell and `disc_reach(0, 0)` admits only `dx == 0`, so the walk
        // ORs exactly the one cell this reads directly — same value, without six `index` bounds and
        // a `sqrt` per call to rediscover it.
        if angle[index] < MIN_SLOPE_DEGREES
            || sampler.get_topology_norm(norm_x, norm_z) & TOPOLOGY_BLOCK != 0
        {
            continue;
        }

        let key = columns[x];
        let cliff = match cached {
            Some((seen, mask)) if seen == key => mask,
            _ => {
                let mask = sampler.get_topology_radius_norm(norm_x, norm_z, CLIFF_RADIUS);
                cached = Some((key, mask));
                mask
            }
        };
        if cliff & CLIFF != 0 {
            continue;
        }

        let (concavity, gradient) = concavity_factor(delta, res, x, z);
        if concavity < MIN_CONCAVITY {
            continue;
        }
        out.push(Paint::shape(x as u32, concavity, gradient));
    }
    out
}

/// `ConcavityFactor` — how far the cell sits below the mean of its eight neighbours, plus the
/// central-difference gradient magnitude. Burst, so every step is f32.
fn concavity_factor(delta: &[f32], res: usize, x: usize, z: usize) -> (f32, f32) {
    let (left, right) = (x - 1, x + 1);
    let (below, above) = (z - 1, z + 1);
    let centre = delta[z * res + x];
    let west = delta[z * res + left];
    let east = delta[z * res + right];
    let north = delta[above * res + x];
    let south = delta[below * res + x];
    let edges = west + east + north + south;
    let corners = delta[below * res + left]
        + delta[below * res + right]
        + delta[above * res + left]
        + delta[above * res + right];

    let dx = east - west;
    let dz = north - south;
    let gradient = (dx * dx + dz * dz).sqrt();
    (mathx::fmax(edges / 4.0 + corners / 4.0 - centre, 0.0), gradient)
}

#[cfg(test)]
mod tests;
