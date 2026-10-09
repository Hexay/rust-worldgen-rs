//! `GenerateRiverTexture` — order 29 at both sizes. Writes the splat map.
//!
//! `AdjustTerrainTexture` walks the same quads as `AdjustTerrainTopology` (see
//! [`adjust::sweep`]), but instead of a threshold it calls `TerrainSplatMap.SetSplat` on
//! **every** cell the quad covers, gravel weight = `fade * opacity`. That is a set, not an add:
//! a cell reached with `fade == 0` still has its gravel driven to zero and the other seven
//! channels renormalised upward. Order therefore matters — rivers are painted newest first, and
//! each write reads back what the previous one left.
//!
//! Size 1000 has no rivers, so this stage is a no-op there and only the 4500 run is evidence.

use crate::stagekit::{StageCtx, StageOut};
use crate::stagekit::path::{adjust, read_remeasured};
use crate::terrain::SPLAT_CHANNELS;
use crate::{terrain::native, unity::slerp};

#[cfg(test)]
mod tests;

pub(crate) fn run(ctx: &StageCtx) -> Result<StageOut, String> {
    let mut splat = ctx.input.splat.clone();
    let res = ctx.terrain.splat_res as usize;
    let sampler = ctx.input.sampler(slerp::Model::default(), true);
    let native = native::RustNative::load(ctx.dll)?;
    let noise = crate::stagekit::terrain_carve::simplex_unsigned(&native);

    let rivers = read_remeasured(ctx, "River")?;
    for river in rivers.iter().rev() {
        if river.splat == 0 {
            continue;
        }
        let channel = channel_of(river.splat)?;
        let splat_res = ctx.terrain.splat_res;
        adjust::sweep(sampler.terrain, splat_res, sampler.slerp, river, true, &noise, |x, z, fade, opacity| {
            // `SetSplat(x, z, Splat, num5 * opacity)` — an argument to a `float` parameter, so
            // this product narrows once at the call.
            let weight = (fade as f64 * opacity as f64) as f32;
            set_splat(&mut splat, res, x as usize, z as usize, channel, weight);
        });
    }

    Ok(StageOut { splat: Some(splat), ..Default::default() })
}

use crate::terrain::splatmap::type_to_index as channel_of;

/// `TerrainSplatMap.SetSplat(int x, int z, int id, float new_val)` and the private five-argument
/// overload it forwards to.
///
/// `old_val` comes from `GetSplat`, which reads `src` — and during world generation `src` and
/// `dst` are the same array (nothing calls `Push`), so it is the value this same pass may already
/// have written. The other channels are rescaled by `(1 - new) / (1 - old)`, which is greater than
/// one whenever the weight *falls*, and the byte conversion below is free to wrap when it does.
fn set_splat(splat: &mut [u8], res: usize, x: usize, z: usize, channel: usize, new_value: f32) {
    let at = |i: usize| (i * res + z) * res + x;
    let old_value = byte2float(splat[at(channel)]);
    if old_value >= 1.0 {
        return;
    }
    // A `float` local, so the quotient rounds before it scales anything.
    let scale = ((1.0 - new_value as f64) / (1.0 - old_value as f64)) as f32;
    for i in 0..SPLAT_CHANNELS {
        splat[at(i)] = if i == channel {
            float2byte(new_value)
        } else {
            float2byte((scale as f64 * byte2float(splat[at(i)]) as f64) as f32)
        };
    }
}

/// `BitUtility.Byte2Float`.
fn byte2float(b: u8) -> f32 {
    (b as f64 * 0.003921569f32 as f64) as f32
}

/// `BitUtility.Float2Byte`. The low mantissa byte is cleared through a `Union32` before the
/// multiply, and the cast is C#'s `conv.u1`: truncate toward zero, then keep the low eight bits.
/// It does not clamp, so a rescaled channel above 1.0 wraps rather than saturating.
fn float2byte(f: f32) -> u8 {
    let f = f32::from_bits(f.to_bits() & 0xFFFF_FF00);
    let scaled = f as f64 * 255.0 + 0.5;
    if scaled.is_nan() {
        return 0;
    }
    (scaled as i64) as u8
}
