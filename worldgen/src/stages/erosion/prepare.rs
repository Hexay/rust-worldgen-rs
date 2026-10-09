//! The two setup jobs that run once before the iteration loop.

use crate::math::mathx;

use super::{Input, TOPOLOGY_HARD_BLOCK, TOPOLOGY_SOFT_BLOCK};

/// `PrepareMapJob` — the i16 map as world metres, plus the indices at or below the ocean.
///
/// The ocean list is `u32` and exactly sized. Millions of cells are ocean, so a `Vec<usize>` grown
/// by `push` costs double the width it needs plus a doubling transient that holds the old and new
/// buffers at once; counting first costs one extra scan, once per run. Measured with the `delta`
/// elision in `scripts/perf/mem.ps1`: see docs/history/PORT-STATUS.md §G.2.
pub(super) fn prepare_height(input: &Input) -> (Vec<f32>, Vec<u32>) {
    let position_y = input.terrain.position.y;
    let size_y = input.terrain.extent.y;
    let mut height = vec![0f32; input.height.len()];

    for i in 0..height.len() {
        height[i] = position_y + mathx::short2float(input.height[i]) * size_y;
    }

    let count = height.iter().filter(|h| **h <= input.ocean_level).count();
    let mut ocean = Vec::with_capacity(count);
    ocean.extend(
        (0..height.len() as u32).filter(|i| height[*i as usize] <= input.ocean_level),
    );

    (height, ocean)
}

/// The columns each row's sweep has to compute — everything outside is deep ocean, and a cell there
/// keeps the flux, velocity and sediment it was allocated with. See docs/perf/PERF-EROSION.md §18.
///
/// One interval per row, which is the right shape for an island: the frozen cells sit at both ends
/// and the active ones are contiguous between them. An inland lake stays active, so this is
/// conservative by construction.
///
/// A cell is frozen only if its whole five-cell neighbourhood is at least `depth` metres under the
/// ocean — the interval is the union of three rows' raw intervals, widened by one — so no active
/// cell ever computes from a frozen neighbour that could itself have received flow.
pub(super) fn active_columns(
    height: &[f32],
    res: usize,
    ocean_level: f32,
    depth: f32,
) -> (Vec<(u32, u32)>, u64) {
    let limit = ocean_level - depth;
    // Negated so a NaN height counts as land rather than as ocean.
    let shallow = |h: &f32| !(*h <= limit);
    let mut deep = 0u64;
    let raw: Vec<(u32, u32)> = (0..res)
        .map(|z| {
            let row = &height[z * res..(z + 1) * res];
            deep += row.iter().filter(|h| !shallow(h)).count() as u64;
            match (row.iter().position(shallow), row.iter().rposition(shallow)) {
                (Some(lo), Some(hi)) => (lo as u32, hi as u32 + 1),
                _ => (0, 0),
            }
        })
        .collect();

    (grow(&raw, res), deep)
}

/// One interval per row, each widened by a cell and unioned with its two neighbours' — the
/// neighbourhood any radius-1 stencil over these rows can reach.
///
/// Applied to the raw depth test it gives the cells the sweep must compute; applied again to that,
/// the cells whose WATER the sweep reads. The second application is why `fill_ocean`, `rain` and
/// `evaporate` can narrow too: outside it, no live cell ever looks at the water.
fn grow(rows: &[(u32, u32)], res: usize) -> Vec<(u32, u32)> {
    (0..res)
        .map(|z| {
            let above = rows[z.saturating_sub(1)];
            let below = rows[(z + 1).min(res - 1)];
            let union = [rows[z], above, below]
                .into_iter()
                .filter(|(lo, hi)| lo < hi)
                .fold(None, |acc: Option<(u32, u32)>, (lo, hi)| match acc {
                    Some((l, h)) => Some((l.min(lo), h.max(hi))),
                    None => Some((lo, hi)),
                });
            match union {
                Some((lo, hi)) => (lo.saturating_sub(1), (hi + 1).min(res as u32)),
                None => (0, 0),
            }
        })
        .collect()
}

/// The rows and columns whose water a live cell can read — [`grow`] applied to the active set.
pub(super) fn water_columns(active: &[(u32, u32)], res: usize) -> Vec<(u32, u32)> {
    grow(active, res)
}

/// `CalcMinHeightMapJob` — the floor erosion may not cut below, relaxed near topology features.
pub(super) fn calc_min_height(height: &[f32], input: &Input, res: usize) -> Vec<f32> {
    let topology_res = input.terrain.splat_res as usize;
    let one_over_size_x = input.terrain.one_over_size_x();
    let mut result = vec![0f32; height.len()];

    // Per-index independent — it reads `height` and `topology` and writes only its own cell — so
    // it chunks under the same argument as every iteration pass.
    input.par.map1(&mut result, 1, |base, part| {
        for (local, out) in part.iter_mut().enumerate() {
            let index = base + local;
            let mut value = height[index];
            if !(value < input.ocean_level) {
                let x = (index % res) as f32;
                let z = (index / res) as f32;
                let norm_x = (x - 0.5) / res as f32;
                let norm_z = (z - 0.5) / res as f32;

                let blocked = topology_radius(
                    input.topology, topology_res, one_over_size_x, 0.0, norm_x, norm_z,
                ) & TOPOLOGY_HARD_BLOCK
                    != 0;

                let mut nearest = 8.0f32;
                let mut radius = 8.0f32;
                while radius > 0.0
                    && !blocked
                    && topology_radius(
                        input.topology, topology_res, one_over_size_x, radius, norm_x, norm_z,
                    ) & TOPOLOGY_SOFT_BLOCK
                        != 0
                {
                    nearest = radius;
                    radius -= 0.25;
                }

                let relax = if blocked { 0.0 } else { mathx::unlerp(0.0, 8.0, nearest) };
                value = mathx::fmax(input.ocean_level, value - 1.0 * relax);
            }
            *out = value;
        }
    });

    result
}

/// `TerrainTopologyMapJobUtil.GetTopologyRadius`. Note that `radius` is a world distance when it
/// sizes the sample window and a pixel count when it thresholds — that mismatch is Facepunch's.
fn topology_radius(
    topology: &[i32],
    res: usize,
    one_over_size_x: f32,
    radius: f32,
    norm_x: f32,
    norm_z: f32,
) -> i32 {
    let extent = one_over_size_x * radius;
    let x_mid = index_of(norm_x, res);
    let z_mid = index_of(norm_z, res);
    let x_min = index_of(norm_x - extent, res);
    let x_max = index_of(norm_x + extent, res);
    let z_min = index_of(norm_z - extent, res);
    let z_max = index_of(norm_z + extent, res);

    let limit = radius * radius;
    let mut bits = 0;
    for z in z_min..=z_max {
        let dz = z as i64 - z_mid as i64;
        let dz2 = dz * dz;
        for x in x_min..=x_max {
            let dx = x as i64 - x_mid as i64;
            if !(((dx * dx + dz2) as f32) > limit) {
                bits |= topology[z * res + x];
            }
        }
    }
    bits
}

fn index_of(normalized: f32, res: usize) -> usize {
    let value = (normalized * res as f32) as i32;
    if value < 0 {
        0
    } else if value as usize > res - 1 {
        res - 1
    } else {
        value as usize
    }
}
