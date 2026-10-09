//! `PaintSplatJob`'s byte-map reads and writes, as Burst compiles them.

use crate::math::mathx;
use crate::terrain::SPLAT_CHANNELS;

/// The job's local `Index(normalized, res)` — truncate, then clamp. Not `TerrainMap.Index`'s twin
/// by accident: it is spelled out again inside the job because Burst cannot call the managed one.
pub(super) fn splat_index(normalized: f32, res: usize) -> usize {
    let value = (normalized * res as f32) as i32;
    value.clamp(0, res as i32 - 1) as usize
}

/// `PaintSplatJob.GetSplat(float, float)` — bilinear over the byte map. Burst compiles `Mathf.Lerp`
/// as f32 throughout, so this is *not* [`crate::unity::lerp`]'s double-widened Mono form.
pub(super) fn get_splat_norm(splat: &[u8], res: usize, norm_x: f32, norm_z: f32, mask: i32) -> f32 {
    let last = res as i32 - 1;
    let fx = norm_x * last as f32;
    let fz = norm_z * last as f32;
    let x0 = (fx as i32).clamp(0, last);
    let z0 = (fz as i32).clamp(0, last);
    let x1 = (x0 + 1).min(last);
    let z1 = (z0 + 1).min(last);

    let at = |x: i32, z: i32| splat_at(splat, res, x as usize, z as usize, mask);
    let tx = fx - x0 as f32;
    let lower = lerp_burst(at(x0, z0), at(x1, z0), tx);
    let upper = lerp_burst(at(x0, z1), at(x1, z1), tx);
    lerp_burst(lower, upper, fz - z0 as f32)
}

/// `PaintSplatJob.GetSplat(int, int)`. Only power-of-two masks are used here; the summing branch is
/// transcribed anyway because the clamp it applies is not obvious from the caller.
fn splat_at(splat: &[u8], res: usize, x: usize, z: usize, mask: i32) -> f32 {
    let read = |channel: usize| splat[(channel * res + z) * res + x];
    if mask > 0 && mask & (mask - 1) == 0 {
        return byte2float(read(mask.trailing_zeros() as usize) as i32);
    }
    let mut total = 0i32;
    for channel in 0..SPLAT_CHANNELS {
        if (1 << channel) & mask != 0 {
            total += read(channel) as i32;
        }
    }
    mathx::saturate(byte2float(total))
}

/// `PaintSplatJob.AddSplat` — see `crate::terrain::splatmap`, which owns the write.
///
/// `Eval::Burst`, because `PaintSplatJob` is `[BurstCompile(FloatMode = FloatMode.Deterministic)]`.
/// Forcing the Mono spelling here costs 11 bytes of 33,554,432 at size 4500.
pub(super) fn add_splat(splat: &mut [u8], res: usize, x: usize, z: usize, channel: usize, d: f32) {
    crate::terrain::splatmap::add_splat(splat, SPLAT_CHANNELS, res, x, z, channel, d, Eval::Burst);
}

/// `Mathf.Lerp` under Burst — f32, with none of Mono's double widening.
fn lerp_burst(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * mathx::saturate(t)
}

/// `math.pow`. The result is quantised to a byte two steps later, so a last-bit difference against
/// Burst's `powf` cannot reach the output.
pub(super) fn pow(x: f32, y: f32) -> f32 {
    x.powf(y)
}

use crate::terrain::splatmap::{byte2float, Eval};
