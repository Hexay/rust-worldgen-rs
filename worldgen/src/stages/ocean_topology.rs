//! `GenerateOceanTopology` — marks every below-water cell as `Ocean`, then removes the marking from
//! the connected component that reaches (0, 0) and re-adds it, spreading only through cells that are
//! neither `Mountain`, `Lake` nor already `Ocean`.
//!
//! The net effect is that `Ocean` ends up on exactly the water body connected to the map corner:
//! the first flood fill erases the corner's component, the second regrows it under a stricter check.
//! Both fills are `ImageProcessing.FloodFill2D`, a scanline fill with an explicit stack — the check
//! reads the very map the action writes, so the traversal order is load-bearing and it is
//! transcribed statement for statement rather than replaced by a queue.
//!
//! Carries no scene data: `Mode`/`Description` are the only fields and neither is read.

use crate::terrain::sample::coordinate;
use crate::terrain::imageprocessing::flood_fill_2d;
use crate::stagekit::{StageCtx, StageOut};
use crate::unity::{clamp01, clamp_int};

const OCEAN: i32 = 1 << 7;
const RIVER: i32 = 1 << 14;
/// `0x810080` — Mountain | Lake | Ocean, the cells the regrow fill refuses to enter.
const BLOCKERS: i32 = 0x810080;

pub(crate) fn run(ctx: &StageCtx) -> Result<StageOut, String> {
    let res = ctx.terrain.splat_res;
    let height_res = ctx.terrain.height_res;
    let height = &ctx.input.height;
    let mut dst = ctx.input.topology.clone();

    if dst.len() != (res * res) as usize {
        return Err(format!("topology is {} cells, expected {}", dst.len(), res * res));
    }
    if height.len() != (height_res * height_res) as usize {
        return Err(format!("height is {} cells, expected {}", height.len(), height_res * height_res));
    }

    let underwater = |x: i32, z: i32| {
        let norm_x = coordinate(x, res);
        let norm_z = coordinate(z, res);
        get_height01(height, height_res, norm_x, norm_z) <= 0.5
    };

    for z in 0..res {
        for i in 0..res {
            let index = (z * res + i) as usize;
            let num = dst[index];
            if !underwater(i, z) {
                dst[index] = num & !OCEAN;
            } else if (num & RIVER) != 0 {
                dst[index] = num | OCEAN;
            }
        }
    }

    flood_fill_2d(
        0,
        0,
        res,
        res,
        &mut dst,
        |dst, x, z| (dst[(z * res + x) as usize] & OCEAN) != 0,
        |dst, x, z| dst[(z * res + x) as usize] &= !OCEAN,
    );

    flood_fill_2d(
        0,
        0,
        res,
        res,
        &mut dst,
        |dst, x, z| (dst[(z * res + x) as usize] & BLOCKERS) == 0 && underwater(x, z),
        |dst, x, z| dst[(z * res + x) as usize] |= OCEAN,
    );

    Ok(StageOut { topology: Some(dst), ..Default::default() })
}

/// `HeightMapData.GetHeight01`, transcribed. `num2`/`num3` and `num12` are float locals and round;
/// the return expression does not — see docs/guides/BIT-EXACT-METHOD.md.
fn get_height01(data: &[i16], res: i32, norm_x: f32, norm_z: f32) -> f32 {
    let last = res - 1;
    let num2 = norm_x * last as f32;
    let num3 = norm_z * last as f32;
    let num4 = num2 as i32;
    let num5 = num3 as i32;
    let num6 = clamp01(num2 - num4 as f32) as f64;
    let num7 = clamp01(num3 - num5 as f32) as f64;
    let num4 = clamp_int(num4, 0, last);
    let num5 = clamp_int(num5, 0, last);

    let num8 = if num2 < last as f32 { 1 } else { 0 };
    let num9 = if num3 < last as f32 { res } else { 0 };
    let num10 = num5 * res + num4;

    let height = short2float(data[num10 as usize]) as f64;
    let height2 = short2float(data[(num10 + num8) as usize]) as f64;
    let height3 = short2float(data[(num10 + num9) as usize]) as f64;
    let height4 = short2float(data[(num10 + num9 + num8) as usize]) as f64;

    let num12 = ((height2 - height) * num6 + height) as f32 as f64;
    (((height4 - height3) * num6 + height3 - num12) * num7 + num12) as f32
}

/// `BitUtility.Short2Float`.
fn short2float(value: i16) -> f32 {
    value as f32 * 3.051944E-05
}

#[cfg(test)]
mod tests;
