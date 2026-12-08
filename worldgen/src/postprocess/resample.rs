//! `heightmapResolution` / `splatmapResolution`: downsample the saved layers.
//!
//! The server sizes its terrain from the bytes (`World.GetCachedHeightMapResolution` is
//! `sqrt(height.len / 2)`, the splat one `sqrt(splat.len / 8)`) and copies every side layer at the
//! splat resolution, so the groups must move together:
//! - height grid (`height`, `terrain`, `water`; `2^n + 1` samples): keep every f-th sample, which
//!   keeps both edges.
//! - side layers (`splat`, `biome`, `alpha` — u8 planes): the rounded mean of each f×f block.
//! - `topology` (i32 bitfield): each bit set when at least half the block has it.

use crate::formats::mapfile::WorldData;

use super::geom;
use super::ops::Resolution;

pub const HEIGHT_LAYERS: [&str; 3] = ["height", "terrain", "water"];
pub const BYTE_LAYERS: [&str; 3] = ["splat", "biome", "alpha"];

pub fn heights(world: &mut WorldData, resolution: Resolution) -> Result<Option<(usize, usize)>, String> {
    let f = resolution.factor();
    if f == 1 {
        return Ok(None);
    }
    let mut dims = None;
    for name in HEIGHT_LAYERS {
        let Some(bytes) = geom::layer_mut(world, name).filter(|l| !l.is_empty()) else { continue };
        let res = geom::side(bytes.len(), 1, 2).ok_or(format!("{name} is not square"))?;
        if (res - 1) % f != 0 {
            return Err(format!("{name}: {res} samples do not divide by {f}"));
        }
        let to = (res - 1) / f + 1;
        let old = geom::shorts(bytes);
        *bytes = (0..to * to)
            .flat_map(|i| old[(i / to) * f * res + (i % to) * f].to_le_bytes())
            .collect();
        dims = Some((res, to));
    }
    Ok(dims)
}

pub fn splats(world: &mut WorldData, resolution: Resolution) -> Result<Option<(usize, usize)>, String> {
    let f = resolution.factor();
    if f == 1 {
        return Ok(None);
    }
    let res = geom::layer(world, "splat").and_then(|s| geom::side(s.len(), 8, 1))
        .ok_or("the splat layer is missing or not 8 square planes")?;
    if res % f != 0 {
        return Err(format!("splat: {res} texels do not divide by {f}"));
    }
    let to = res / f;
    for name in BYTE_LAYERS {
        let Some(bytes) = geom::layer_mut(world, name).filter(|l| !l.is_empty()) else { continue };
        let planes = bytes.len() / (res * res);
        if planes * res * res != bytes.len() {
            return Err(format!("{name} is not a whole number of {res}x{res} planes"));
        }
        *bytes = (0..planes * to * to).map(|i| mean_block(bytes, res, f, i / (to * to), (i / to) % to, i % to)).collect();
    }
    if let Some(bytes) = geom::layer_mut(world, "topology").filter(|l| !l.is_empty()) {
        if bytes.len() != res * res * 4 {
            return Err(format!("topology is not {res}x{res}"));
        }
        let old = geom::ints(bytes);
        *bytes = (0..to * to).flat_map(|i| majority(&old, res, f, i / to, i % to).to_le_bytes()).collect();
    }
    Ok(Some((res, to)))
}

pub fn mean_block(bytes: &[u8], res: usize, f: usize, plane: usize, row: usize, col: usize) -> u8 {
    let mut sum = 0usize;
    for r in row * f..(row + 1) * f {
        let base = (plane * res + r) * res;
        sum += bytes[base + col * f..base + (col + 1) * f].iter().map(|&b| b as usize).sum::<usize>();
    }
    ((sum + f * f / 2) / (f * f)) as u8
}

pub fn majority(old: &[i32], res: usize, f: usize, row: usize, col: usize) -> i32 {
    let mut counts = [0usize; 32];
    for r in row * f..(row + 1) * f {
        for &v in &old[r * res + col * f..r * res + (col + 1) * f] {
            for (bit, count) in counts.iter_mut().enumerate() {
                *count += (v >> bit & 1) as usize;
            }
        }
    }
    counts.iter().enumerate().filter(|(_, &c)| c * 2 >= f * f).fold(0i32, |acc, (bit, _)| acc | 1 << bit)
}
