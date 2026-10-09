//! `TerrainSplatMap` — the eight-channel weight map every texture and splat stage writes through.
//!
//! One home for it because the write is not the obvious one. Setting a channel re-reads the
//! *quantised* byte weight and rescales the other seven so the cell still sums to one, requantising
//! each; repeated hits on a cell therefore do not accumulate in float, they round-trip through the
//! byte map every time. Two stages transcribing that separately is two chances to get it wrong.
//!
//! **The same method has two numeric behaviours, chosen by its caller**, which is why this takes an
//! [`Eval`] rather than picking a spelling:
//!
//! - `GenerateErosionSplat` reaches it from `PaintSplatJob`, which is
//!   `[BurstCompile(FloatMode = FloatMode.Deterministic)]`. Burst evaluates in f32 throughout.
//! - The texture stages reach it from `PathList.AdjustTerrainTexture`, plain managed code, where
//!   Mono evaluates every float expression in double and rounds only at a store to a float local —
//!   so `float num2 = (1f - new_val) / (1f - old_val);` rounds once, and
//!   `(byte)(union.f * 255f + 0.5f)`, which has no float local at all, never rounds early.
//!
//! Measured, not assumed: forcing the wide spelling on `GenerateErosionSplat` breaks it at size
//! 4500, and `GenerateRoadTexture` needs the wide spelling to reach EXACT at all. A single shared spelling is wrong for one caller or the other.

/// Which compiler evaluated the call site. See the module header — this is not a tuning knob.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Eval {
    /// Inside a `[BurstCompile]` job: f32 throughout.
    Burst,
    /// Plain managed code: every expression evaluates in double, rounding at stores to float locals.
    Mono,
}

/// `TerrainSplat.TypeToIndex` — the channel a single-bit splat id names. The C# throws on anything
/// that is not exactly one bit, so an id with two set is a transcription error, not a mask.
pub(crate) fn type_to_index(splat: i32) -> Result<usize, String> {
    if splat > 0 && splat & (splat - 1) == 0 && (splat.trailing_zeros() as usize) < crate::terrain::SPLAT_CHANNELS
    {
        Ok(splat.trailing_zeros() as usize)
    } else {
        Err(format!("splat id {splat} is not a single channel"))
    }
}

/// `BitUtility.Byte2Float`. `(float)b * 0.003921569f` narrows at the return either way, and both
/// operands are exact in f32, so the two evaluations agree — no `Eval` needed.
pub(crate) fn byte2float(b: i32) -> f32 {
    b as f32 * 0.003921569
}

/// `BitUtility.Float2Byte`. The `Union32` dance zeroes byte 0 of the float — the low eight mantissa
/// bits — before scaling, and the `(byte)` cast truncates rather than rounds. There is no clamp, so
/// a rescaled weight above 1.0 wraps: 1.2 becomes 50, not 255.
/// The `as i32 as u8` is load-bearing: C#'s `(byte)` cast wraps, Rust's `as u8` saturates. A weight
/// rescaled above 1.0 must come out as 50 (306 & 0xFF), not 255.
pub(crate) fn float2byte(value: f32, eval: Eval) -> u8 {
    let truncated = f32::from_bits(value.to_bits() & 0xFFFF_FF00);
    // No f32 intermediate on the Mono side: the wide value goes straight to `conv.u1`.
    let truncated_int = match eval {
        Eval::Burst => (truncated * 255.0 + 0.5) as i32,
        Eval::Mono => (truncated as f64 * 255.0 + 0.5) as i32,
    };
    truncated_int as u8
}

/// The private `SetSplat(x, z, id, old_val, new_val)` both public entry points funnel into.
///
/// `AddSplat` reaches it with `new = saturate(old + d)`; the four-argument `SetSplat` reaches it
/// with `new` given outright. A channel already at 1.0 returns early — no rescale, no write.
#[allow(clippy::too_many_arguments)]
pub(crate) fn set_splat(
    splat: &mut [u8],
    channels: usize,
    res: usize,
    x: usize,
    z: usize,
    channel: usize,
    old_val: f32,
    new_val: f32,
    eval: Eval,
) {
    if old_val >= 1.0 {
        return;
    }
    let scale = match eval {
        Eval::Burst => (1.0 - new_val) / (1.0 - old_val),
        // `float num2 = …` stores once, so the whole expression rounds once.
        Eval::Mono => ((1.0 - new_val as f64) / (1.0 - old_val as f64)) as f32,
    };
    for i in 0..channels {
        let at = (i * res + z) * res + x;
        splat[at] = if i == channel {
            float2byte(new_val, eval)
        } else {
            let weight = byte2float(splat[at] as i32);
            let scaled = match eval {
                Eval::Burst => scale * weight,
                // The product narrows at the Float2Byte call, so it rounds once.
                Eval::Mono => (scale as f64 * weight as f64) as f32,
            };
            float2byte(scaled, eval)
        };
    }
}

/// `AddSplat(int x, int z, int id, float d)` — saturating add against the quantised weight.
#[allow(clippy::too_many_arguments)]
pub(crate) fn add_splat(
    splat: &mut [u8],
    channels: usize,
    res: usize,
    x: usize,
    z: usize,
    channel: usize,
    d: f32,
    eval: Eval,
) {
    let old_val = byte2float(splat[(channel * res + z) * res + x] as i32);
    let new_val = crate::math::mathx::saturate(old_val + d);
    set_splat(splat, channels, res, x, z, channel, old_val, new_val, eval);
}

#[cfg(test)]
mod tests;
