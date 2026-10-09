//! Eight-lane `OutputFluxJob` and `AdjustWaterByFluxJob`.

use std::arch::x86_64::*;

use crate::math::simdx;
use crate::runtime::par::Cells;

use super::super::{DT, GRAVITY, PIPE_AREA};

/// `OutputFluxJob` for 8 interior cells of one row, default quirks (`csum_pairs`, `ftz`,
/// no `fma_flux`).
#[target_feature(enable = "avx2")]
pub(crate) unsafe fn flux8(
    base: usize,
    flux_part: &mut [[f32; 4]],
    height: &[f32],
    water: impl Cells<f32>,
    res: usize,
    cell_area: f32,
    local: usize,
) {
    const DT_AREA: f32 = DT * PIPE_AREA;
    let index = base + local;
    let zero = _mm256_setzero_ps();

    let surface = |i: usize| {
        _mm256_add_ps(
            _mm256_loadu_ps(height.as_ptr().add(i)),
            _mm256_loadu_ps(water.ptr().add(i)),
        )
    };
    let here = surface(index);
    let others = [
        surface(index - 1),
        surface(index + 1),
        surface(index + res),
        surface(index - res),
    ];

    let src = flux_part.as_mut_ptr().add(local) as *mut f32;
    let carried = simdx::load4(src);

    let mut u = [zero; 4];
    for k in 0..4 {
        let pressure =
            _mm256_mul_ps(_mm256_set1_ps(GRAVITY), _mm256_sub_ps(here, others[k]));
        let raised = _mm256_add_ps(
            carried[k],
            _mm256_mul_ps(_mm256_set1_ps(DT_AREA), pressure),
        );
        u[k] = simdx::fmax(zero, raised);
    }

    // csum as the pairwise (x+y)+(z+w) a horizontal add produces — four lane-wise adds across the
    // four planes, never a reduction across lanes.
    let total = _mm256_add_ps(_mm256_add_ps(u[0], u[1]), _mm256_add_ps(u[2], u[3]));
    let scale = simdx::fmin(
        _mm256_set1_ps(1.0),
        _mm256_div_ps(
            _mm256_mul_ps(
                _mm256_loadu_ps(water.ptr().add(index)),
                _mm256_set1_ps(cell_area),
            ),
            _mm256_mul_ps(total, _mm256_set1_ps(DT)),
        ),
    );

    let mut out = [zero; 4];
    for k in 0..4 {
        out[k] = simdx::ftz(_mm256_mul_ps(u[k], scale));
    }
    simdx::store4(src, out);
}

/// `AdjustWaterByFluxJob` for 8 interior cells of one row, default quirks (`csum_pairs`,
/// no `fma_water`).
#[target_feature(enable = "avx2")]
#[allow(clippy::too_many_arguments)]
pub(crate) unsafe fn adjust8(
    base: usize,
    water_part: &mut [f32],
    velocity_part: &mut [[f32; 2]],
    flux: impl Cells<[f32; 4]>,
    res: usize,
    inv_cell_area: f32,
    local: usize,
) {
    let index = base + local;
    let dt = _mm256_set1_ps(DT);
    let half = _mm256_set1_ps(0.5);
    let flux0 = flux.ptr() as *const f32;
    // Four extra transposes, not four `vgatherdps`: measured 1.5x faster on Zen 4, because a
    // 32-bit gather issues eight separate loads and does not beat a shuffle network.
    let lane = |cell: usize, k: usize| simdx::load4(flux0.add(cell * 4))[k];

    let out = simdx::load4(flux0.add(index * 4));
    // Each neighbour's outflow toward this cell is its opposite component.
    let from_left = lane(index - 1, 1);
    let from_right = lane(index + 1, 0);
    let from_up = lane(index + res, 3);
    let from_down = lane(index - res, 2);

    let outflow =
        _mm256_add_ps(_mm256_add_ps(out[0], out[1]), _mm256_add_ps(out[2], out[3]));
    let inflow = _mm256_add_ps(
        _mm256_add_ps(_mm256_add_ps(from_left, from_right), from_up),
        from_down,
    );
    let net = _mm256_mul_ps(dt, _mm256_sub_ps(inflow, outflow));

    let dx = _mm256_mul_ps(
        _mm256_sub_ps(_mm256_add_ps(_mm256_sub_ps(from_left, out[0]), out[1]), from_right),
        half,
    );
    let dz = _mm256_mul_ps(
        _mm256_sub_ps(_mm256_add_ps(_mm256_sub_ps(from_up, out[2]), out[3]), from_down),
        half,
    );

    let w = _mm256_loadu_ps(water_part.as_ptr().add(local));
    _mm256_storeu_ps(
        water_part.as_mut_ptr().add(local),
        _mm256_add_ps(w, _mm256_mul_ps(net, _mm256_set1_ps(inv_cell_area))),
    );

    let vp = velocity_part.as_mut_ptr().add(local) as *mut f32;
    let (vx, vy) = simdx::load2(vp);
    simdx::store2(
        vp,
        _mm256_add_ps(vx, _mm256_mul_ps(dx, dt)),
        _mm256_add_ps(vy, _mm256_mul_ps(dz, dt)),
    );
}
