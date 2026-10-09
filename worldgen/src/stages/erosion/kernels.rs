//! The per-cell arithmetic, one kernel per Burst job. This is the transcription of the C# and the
//! only place float operations happen — `passes.rs` decides how it is chunked, never what it
//! computes. Every kernel writes only its own index and reads only arrays it does not write, which
//! is what makes the chunking free (see `par`).

mod transport;

use crate::math::mathx::{self, Trig};
use crate::runtime::par::Cells;

use super::{
    Quirks, DISSOLVE_RATE, DT, GRAVITY, MIN_ANGLE, PIPE_AREA, PIPE_LENGTH, SEDIMENT_CAPACITY,
};

pub(super) use transport::{band_hops, transport_domain, transport_sediment, HOPS};

#[allow(clippy::too_many_arguments)]
pub(super) fn output_flux(
    base: usize,
    flux_part: &mut [[f32; 4]],
    height: &[f32],
    water: impl Cells<f32>,
    res: usize,
    cell_area: f32,
    quirks: Quirks,
) {
    let vector = quirks.csum_pairs && quirks.ftz && !quirks.fma_flux && super::simd_available();
    let len = flux_part.len();
    let mut local = 0;
    while local < len {
        let index = base + local;
        let x = index % res;
        let z = index / res;
        if x == 0 || z == 0 || x == res - 1 || z == res - 1 {
            flux_part[local] = [0.0; 4];
            local += 1;
            continue;
        }

        #[cfg(target_arch = "x86_64")]
        if vector && x + 8 < res && local + 8 <= len {
            // SAFETY: AVX2 via `vector` (`simd_available`); `local + 8 <= len` bounds `flux_part`, and `z`
            // interior with `x + 8 < res` keeps `index ± res + 8` inside the `res * res` maps `run::run` allocates.
            unsafe { super::simd::flux8(base, flux_part, height, water, res, cell_area, local) };
            local += 8;
            continue;
        }

        let surface = height[index] + water.at(index);
        let neighbours = neighbours(x, z, res);
        let mut updated = [0f32; 4];
        for k in 0..4 {
            let other = height[neighbours[k]] + water.at(neighbours[k]);
            let pressure = GRAVITY * (surface - other) / PIPE_LENGTH;
            let carried = flux_part[local][k];
            let raised = if quirks.fma_flux {
                (DT * PIPE_AREA).mul_add(pressure, carried)
            } else {
                carried + DT * PIPE_AREA * pressure
            };
            updated[k] = mathx::fmax(0.0, raised);
        }

        // Caps outflow at the water actually present. csum == 0 makes this 1/0 = inf or 0/0 = NaN;
        // math.min(1, NaN) is 1 in Unity.Mathematics, which is why mathx::fmin exists.
        let total = if quirks.csum_pairs {
            (updated[0] + updated[1]) + (updated[2] + updated[3])
        } else {
            mathx::csum4(updated)
        };
        let scale = mathx::fmin(1.0, water.at(index) * cell_area / (total * DT));
        let flush = if quirks.ftz { mathx::ftz } else { |x| x };
        flux_part[local] = [
            flush(updated[0] * scale),
            flush(updated[1] * scale),
            flush(updated[2] * scale),
            flush(updated[3] * scale),
        ];
        local += 1;
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn adjust_water_by_flux(
    base: usize,
    water_part: &mut [f32],
    velocity_part: &mut [[f32; 2]],
    flux: impl Cells<[f32; 4]>,
    res: usize,
    inv_cell_area: f32,
    quirks: Quirks,
) {
    let vector = quirks.csum_pairs && !quirks.fma_water && super::simd_available();
    let len = water_part.len();
    let mut local = 0;
    while local < len {
        let index = base + local;
        let x = index % res;
        let z = index / res;
        if x == 0 || z == 0 || x == res - 1 || z == res - 1 {
            velocity_part[local] = [0.0; 2];
            local += 1;
            continue;
        }

        #[cfg(target_arch = "x86_64")]
        if vector && x + 8 < res && local + 8 <= len {
            // SAFETY: as `flux8` in `output_flux`, over `flux`; `velocity_part` is as long as `water_part`
            // only because the one caller (`flux_to_erode_sweep`) slices both `hi - lo` — unchecked here.
            unsafe {
                super::simd::adjust8(
                    base, water_part, velocity_part, flux, res, inv_cell_area, local,
                )
            };
            local += 8;
            continue;
        }

        let out = flux.at(index);
        let outflow = if quirks.csum_pairs {
            (out[0] + out[1]) + (out[2] + out[3])
        } else {
            mathx::csum4(out)
        };
        let n = neighbours(x, z, res);
        // Each neighbour's outflow toward this cell is its opposite component.
        let from_left = flux.at(n[0])[1];
        let from_right = flux.at(n[1])[0];
        let from_up = flux.at(n[2])[3];
        let from_down = flux.at(n[3])[2];
        let inflow = from_left + from_right + from_up + from_down;

        let net = DT * (inflow - outflow);
        let delta = [
            (from_left - out[0] + out[1] - from_right) * 0.5,
            (from_up - out[2] + out[3] - from_down) * 0.5,
        ];

        if quirks.fma_water {
            water_part[local] = net.mul_add(inv_cell_area, water_part[local]);
            velocity_part[local][0] = delta[0].mul_add(DT, velocity_part[local][0]);
            velocity_part[local][1] = delta[1].mul_add(DT, velocity_part[local][1]);
        } else {
            water_part[local] += net * inv_cell_area;
            velocity_part[local][0] += delta[0] * DT;
            velocity_part[local][1] += delta[1] * DT;
        }
        local += 1;
    }
}

/// `(left, right, z+1, z-1)` — the order the flux components are indexed in.
fn neighbours(x: usize, z: usize, res: usize) -> [usize; 4] {
    [
        z * res + x - 1,
        z * res + x + 1,
        (z + 1) * res + x,
        (z - 1) * res + x,
    ]
}

/// `TileCalculateAngleMap`, flattened — the 32x32 tiling covers exactly `1..res-1` in both axes
/// (adjacent tiles overlap by one column and write the same value).
///
/// Two oddities in the original, both reproduced verbatim: the x derivative is sampled on row
/// `z-1` rather than row `z`, and the gradient is normalised, squared, normalised again, then
/// divided by that square — so the divisor is ~1 but not exactly 1, and the result is not the
/// cosine it looks like.
pub(super) fn calculate_angles(
    base: usize,
    angle_part: &mut [f32],
    height: &[f32],
    res: usize,
    norm_y: f32,
    trig: Trig,
    // Columns to write, clamped to the interior the job covers. A caller under the erosion freeze
    // passes the live run; anything else passes the whole row. Cells outside keep whatever the
    // scratch held, which only a live cell would read — and `erode` is narrowed to the same run.
    cols: (usize, usize),
) {
    let (x0, x1) = (cols.0.max(1), cols.1.min(res - 1));
    if x0 >= x1 {
        return;
    }
    let first_row = base / res;
    for local_row in 0..angle_part.len() / res {
        let z = first_row + local_row;
        if z == 0 || z >= res - 1 {
            continue;
        }
        let row_below = res * (z - 1);
        let row_above = res * (z + 1);

        let mut first = x0;
        // Per ROW, not per map. `fidx` is the identity for every index below 2^24, and this row
        // touches nothing above `row_above + res - 1` — so the vector kernel is valid for every row
        // under the bound even when the map as a whole crosses it (4097^2 > 2^24 at size 4500).
        #[cfg(target_arch = "x86_64")]
        if trig == Trig::Burst && res * (z + 2) <= (1 << 24) && super::simd_available() {
            let row = &mut angle_part[local_row * res..(local_row + 1) * res];
            // SAFETY: AVX2 via `simd_available`; `row` is `res` long with `x1 <= res - 1`, and the reads span
            // `row_below + x0 - 1 ..= row_above + x1 - 2`, inside the `res * res` `height` as `x0 >= 1`, `z < res - 1`.
            first = unsafe {
                super::simd::angles_row(row, height, row_below, row_above, norm_y, (x0, x1))
            };
        }

        for x in first..x1 {
            // The game builds these indices as a float4 and casts back to int, so above 2^24 they
            // round to even and it samples the wrong cell. Exact below res ~1900, not above.
            let dx = (height[fidx(row_below + x + 1)] - height[fidx(row_below + x - 1)]) * -0.5;
            let dz = (height[fidx(row_above + x - 1)] - height[fidx(row_below + x - 1)]) * -0.5;
            let normal = mathx::normalize3([dx, norm_y, dz]);
            let squared = mathx::dot3(normal, normal);
            // `normalize3(n)[1]` is `n[1] * rsqrt(dot3(n, n))` and `squared` is that same `dot3`,
            // so reusing it is an identity, not an approximation — same rsqrt of the same value.
            let up_dot = normal[1] * mathx::rsqrt(squared);
            angle_part[local_row * res + x] = trig.acos(mathx::clamp(up_dot / squared, -1.0, 1.0));
        }
    }
}

/// A flat index round-tripped through `f32`, as `TileCalculateAngleMap`'s `float4` does.
pub(super) fn fidx(index: usize) -> usize {
    (index as f32) as usize
}

/// `angle_part` is indexed by `local`, not by the absolute cell index the other maps use. That is
/// what lets [`super::passes::flux_to_erode_sweep`] hand it one row of scratch rather than the
/// whole 64 MB map.
#[allow(clippy::too_many_arguments)]
pub(super) fn erode_and_deposit(
    base: usize,
    sediment_part: &mut [f32],
    height_dst_part: &mut [f32],
    water_part: &mut [f32],
    min_height: &[f32],
    height: &[f32],
    // Row-local like `angle_part`, not absolute like `height`: the fused sweep writes this row in
    // `adjust_water_by_flux` one call earlier, and taking the row rather than the map is what says
    // this kernel never reads another band's velocity.
    velocity_part: &[[f32; 2]],
    angle_part: &[f32],
    trig: Trig,
) {
    // The vector run starts where its non-temporal store is aligned, not at zero, so the scalar
    // kernel owns a head as well as a tail. See `simd::aligned_run`.
    let mut vectorised = 0..0;
    #[cfg(target_arch = "x86_64")]
    if matches!(trig, Trig::Burst | Trig::BurstAsin) && super::simd_available() {
        // SAFETY: AVX2 via `simd_available`. `erode_block` indexes every `*_part` to `sediment_part.len()` and
        // `height`/`min_height` to `base +` that: equal `hi - lo` slices of `res * res` maps at the one caller, unchecked here.
        vectorised = unsafe {
            super::simd::erode_block(
                base, sediment_part, height_dst_part, water_part, min_height, height,
                velocity_part, angle_part,
            )
        };
    }

    let len = sediment_part.len();
    for local in (0..vectorised.start).chain(vectorised.end..len) {
        let index = base + local;
        let slope = mathx::fmax(MIN_ANGLE, angle_part[local]);
        let capacity = SEDIMENT_CAPACITY * trig.sin(slope) * mathx::length2(velocity_part[local]);
        let depth_damping = 1.0 - mathx::smoothstep(0.0, 10.0, water_part[local]);
        let carried = sediment_part[local];

        let step = DT * DISSOLVE_RATE * (capacity - carried) * depth_damping;
        let mut change = (if capacity > carried { 1.0 } else { -1.0 }) * step;
        change = mathx::fmax(change, 0.0);

        let before = height[index];
        let after = mathx::fmax(before - change, min_height[index]);
        // Re-derived from the clamped height, so material that could not be cut is not carried.
        change = after - (before - change);

        height_dst_part[local] = after;
        sediment_part[local] += change;
        water_part[local] += change;
    }
}
