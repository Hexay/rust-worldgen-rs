//! Eight-lane transcriptions of the hot `kernels` bodies.
//!
//! Each is the scalar kernel with every scalar replaced by a lane, in the same order — see
//! `crate::math::simdx` for why that is bit-safe and which instructions are off limits. The scalar
//! kernels remain the reference: these run only on AVX2 and only under the default quirks, and
//! every one of them falls back to the scalar loop for the row edges and the tail.

#![cfg(target_arch = "x86_64")]

use std::arch::x86_64::*;
use std::ops::Range;

use crate::math::simdx;

use super::{
    DISSOLVE_RATE, DT, MIN_ANGLE, SEDIMENT_CAPACITY,
};

mod flow;

pub(crate) use crate::math::simdx::available;
pub(crate) use flow::{adjust8, flux8};

/// The whole-vector run of `[0, len)` whose `dst` addresses are 32-byte aligned, or `None` when
/// there is not one.
///
/// `_mm256_stream_ps` faults on an unaligned address, unlike `_mm256_storeu_ps`, so a kernel that
/// wants a non-temporal store has to find its own alignment rather than assume it. Stepping by 8
/// from an aligned start keeps every later address aligned, since 8 `f32` is exactly 32 bytes.
///
/// **The bits do not depend on which side of this boundary a cell falls.** A lane is the scalar
/// kernel applied to one element (see `crate::math::simdx`), so moving the split moves only which code
/// computes a value, never the value. The 512-iteration fixture is what holds that claim.
#[inline]
fn aligned_run(dst: *const f32, len: usize) -> Option<Range<usize>> {
    let head = dst.align_offset(32);
    if head == usize::MAX || head >= len {
        return None;
    }
    let end = head + simdx::body8(len - head);
    (end > head).then_some(head..end)
}

/// Publishes this worker's non-temporal stores.
///
/// Streaming stores are weakly ordered and can be observed after later ordinary ones, so a chunk's
/// rows are not reliably visible to the next pass until this runs. Called once per worker per pass
/// rather than per row: nothing inside a pass reads what it streamed, so the only reader that
/// matters is on the far side of `par`'s barrier.
#[inline]
pub(crate) fn publish_streams() {
    // SAFETY: `sfence` is SSE, baseline on the x86_64 this module is gated to, and touches no memory.
    unsafe { _mm_sfence() };
}

/// `TileCalculateAngleMap` for one row, `Trig::Burst`. Returns the first `x` it did not write.
///
/// The caller must have checked that every index THIS ROW touches — up to `row_above + res - 1` —
/// stays below 2^24, so the `fidx` float round-trip in the scalar kernel is the identity and can be
/// dropped here. That is a per-row bound: a map whose last rows cross 2^24 still runs every earlier
/// row through here.
#[target_feature(enable = "avx2")]
pub(crate) unsafe fn angles_row(
    angle_row: &mut [f32],
    height: &[f32],
    row_below: usize,
    row_above: usize,
    norm_y: f32,
    cols: (usize, usize),
) -> usize {
    let vy = _mm256_set1_ps(norm_y);
    let half = _mm256_set1_ps(-0.5);
    let one = _mm256_set1_ps(1.0);
    let neg_one = _mm256_set1_ps(-1.0);

    let mut x = cols.0;
    while x + 8 <= cols.1 {
        let hb_p1 = _mm256_loadu_ps(height.as_ptr().add(row_below + x + 1));
        let hb_m1 = _mm256_loadu_ps(height.as_ptr().add(row_below + x - 1));
        let ha_m1 = _mm256_loadu_ps(height.as_ptr().add(row_above + x - 1));

        let dx = _mm256_mul_ps(_mm256_sub_ps(hb_p1, hb_m1), half);
        let dz = _mm256_mul_ps(_mm256_sub_ps(ha_m1, hb_m1), half);

        let normal = simdx::normalize3([dx, vy, dz]);
        let squared = simdx::dot3(normal, normal);
        // See the scalar kernel: reusing `squared` instead of normalising twice is an identity.
        let up_dot = _mm256_mul_ps(normal[1], simdx::rsqrt(squared));
        let arg = simdx::clamp(_mm256_div_ps(up_dot, squared), neg_one, one);

        _mm256_storeu_ps(angle_row.as_mut_ptr().add(x), simdx::acos_sleef(arg));
        x += 8;
    }
    x
}

/// `ErosionAndDepositionJob`. Returns the range of `local` it wrote; the caller runs the scalar
/// kernel over both sides of it.
///
/// The range starts at this row's first 32-byte-aligned `height_dst` element rather than at zero,
/// because that store is non-temporal — see [`aligned_run`]. `height_res` is 4097 at size 4500,
/// an odd stride, so consecutive rows begin at every one of the eight alignments in turn and no
/// fixed offset would do. The cost is at most seven leading cells handed to the scalar loop, which
/// already owns the tail.
#[target_feature(enable = "avx2")]
#[allow(clippy::too_many_arguments)]
pub(crate) unsafe fn erode_block(
    base: usize,
    sediment_part: &mut [f32],
    height_dst_part: &mut [f32],
    water_part: &mut [f32],
    min_height: &[f32],
    height: &[f32],
    velocity_part: &[[f32; 2]],
    angle_part: &[f32],
) -> Range<usize> {
    const K: f32 = DT * DISSOLVE_RATE;
    let min_angle = _mm256_set1_ps(MIN_ANGLE);
    let zero = _mm256_setzero_ps();
    let one = _mm256_set1_ps(1.0);

    let Some(run) = aligned_run(height_dst_part.as_ptr(), sediment_part.len()) else {
        return 0..0;
    };
    for local in run.clone().step_by(8) {
        let index = base + local;
        // `angle_part` and `velocity_part` are row-local; `height` and `min_height` are absolute.
        // See `erode_and_deposit`.
        let slope = simdx::fmax(min_angle, _mm256_loadu_ps(angle_part.as_ptr().add(local)));

        let (vx, vy) = simdx::load2(velocity_part.as_ptr().add(local) as *const f32);
        let capacity = _mm256_mul_ps(
            _mm256_mul_ps(_mm256_set1_ps(SEDIMENT_CAPACITY), simdx::sin_sleef(slope)),
            simdx::length2(vx, vy),
        );

        let water = _mm256_loadu_ps(water_part.as_ptr().add(local));
        let damping = _mm256_sub_ps(one, simdx::smoothstep(zero, _mm256_set1_ps(10.0), water));

        let carried = _mm256_loadu_ps(sediment_part.as_ptr().add(local));
        let step = _mm256_mul_ps(
            _mm256_mul_ps(_mm256_set1_ps(K), _mm256_sub_ps(capacity, carried)),
            damping,
        );
        let sign = _mm256_blendv_ps(
            _mm256_set1_ps(-1.0),
            one,
            _mm256_cmp_ps(capacity, carried, _CMP_GT_OQ),
        );
        let mut change = simdx::fmax(_mm256_mul_ps(sign, step), zero);

        let before = _mm256_loadu_ps(height.as_ptr().add(index));
        let cut = _mm256_sub_ps(before, change);
        // Re-derived from the clamped height, so material that could not be cut is not carried.
        let after = simdx::fmax(cut, _mm256_loadu_ps(min_height.as_ptr().add(index)));
        change = _mm256_sub_ps(after, cut);

        // `height_dst` is written at every index and read by nothing until the next iteration, so
        // the ordinary store's read-for-ownership fetches 64 MB per iteration purely to overwrite
        // it. The other two are read-modify-write and stay cached.
        _mm256_stream_ps(height_dst_part.as_mut_ptr().add(local), after);
        _mm256_storeu_ps(sediment_part.as_mut_ptr().add(local), _mm256_add_ps(carried, change));
        _mm256_storeu_ps(water_part.as_mut_ptr().add(local), _mm256_add_ps(water, change));
    }
    run
}

/// `TransportSedimentJob` over one row segment — `sediment_run[0]` is at row position `x` of row
/// `z`, and the whole run stays in that row. Returns the first `local` it did not write.
///
/// The one pass here that is a genuine gather. `_mm256_cvttps_epi32` is the vector form of the
/// `cvttss2si` Burst emits for the C#'s `(int)`, so NaN and out-of-range arguments land on
/// `i32::MIN` here exactly as they do in the game — which is why the clamp is in `i32` and not in
/// float. Clamping the float first would be faster to justify and would round the overflow case the
/// other way. See `crate::math::mathx::float2int` and `crate::runtime::domain`.
#[target_feature(enable = "avx2")]
pub(crate) unsafe fn transport_run(
    sediment_run: &mut [f32],
    source: &[f32],
    velocity: &[[f32; 2]],
    x: usize,
    z: usize,
    res: usize,
) -> Range<usize> {
    let dt = _mm256_set1_ps(DT);
    let lanes = _mm256_setr_ps(0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0);
    let zf = _mm256_set1_ps(z as f32);
    let lo = _mm256_setzero_si256();
    let hi = _mm256_set1_epi32(res as i32 - 1);
    let stride = _mm256_set1_epi32(res as i32);

    let Some(run) = aligned_run(sediment_run.as_ptr(), sediment_run.len()) else {
        return 0..0;
    };
    for local in run.clone().step_by(8) {
        let (vx, vz) = simdx::load2(velocity.as_ptr().add(local) as *const f32);
        let xf = _mm256_add_ps(_mm256_set1_ps((x + local) as f32), lanes);

        let sx = _mm256_cvttps_epi32(_mm256_sub_ps(xf, _mm256_mul_ps(dt, vx)));
        let sz = _mm256_cvttps_epi32(_mm256_sub_ps(zf, _mm256_mul_ps(dt, vz)));
        let cx = _mm256_min_epi32(_mm256_max_epi32(sx, lo), hi);
        let cz = _mm256_min_epi32(_mm256_max_epi32(sz, lo), hi);

        let index = _mm256_add_epi32(_mm256_mullo_epi32(cz, stride), cx);
        let gathered = _mm256_i32gather_ps::<4>(source.as_ptr(), index);
        // Every index of `sediment` is written here and none is read, so the ordinary store's
        // read-for-ownership is 64 MB of pure waste per iteration. See `erode_block`.
        _mm256_stream_ps(sediment_run.as_mut_ptr().add(local), gathered);
    }
    run
}
