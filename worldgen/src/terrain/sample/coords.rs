use crate::terrain::Terrain;
use crate::unity::{clamp_int, v3, Vec3};

use super::SHORT_2_FLOAT;

/// `TerrainMeta.NormalizeX`. The subtraction is *not* rounded to f32: the whole expression
/// evaluates in double and narrows once at the end. Measured, not assumed — see
/// `normals::normalize_candidates`, where the f32 subtraction scores 0%.
pub(crate) fn normalize_x(terrain: &Terrain, x: f32) -> f32 {
    ((x as f64 - terrain.position.x as f64) * terrain.one_over_size_x() as f64) as f32
}

pub(crate) fn normalize_z(terrain: &Terrain, z: f32) -> f32 {
    ((z as f64 - terrain.position.z as f64) * terrain.one_over_size_x() as f64) as f32
}

/// `TerrainMeta.NormalizeY`, and the one place it is spelled.
///
/// The game multiplies by the `f32` field [`Terrain::one_over_size_y`], not an exact
/// `1.0 / extent.y` in `f64`. One copy is the point — a spelling with five homes is a spelling
/// that gets fixed in one of them.
pub(crate) fn normalize_y(terrain: &Terrain, y: f32) -> f32 {
    ((y as f64 - terrain.position.y as f64) * terrain.one_over_size_y() as f64) as f32
}

/// `TerrainMeta.DenormalizeX`. Wide for the same reason [`normalize_x`] is — one expression with no
/// float local in it. Spelled in f32 it moves every road's first node by an ulp.
pub(crate) fn denormalize_x(terrain: &Terrain, norm_x: f32) -> f32 {
    (terrain.position.x as f64 + norm_x as f64 * terrain.extent.x as f64) as f32
}

pub(crate) fn denormalize_z(terrain: &Terrain, norm_z: f32) -> f32 {
    (terrain.position.z as f64 + norm_z as f64 * terrain.extent.z as f64) as f32
}

/// `TerrainMeta.DenormalizeY`, and the height map's `Position.y + height01 * Size.y`.
pub(crate) fn denormalize_y(terrain: &Terrain, norm_y: f32) -> f32 {
    (terrain.position.y as f64 + norm_y as f64 * terrain.extent.y as f64) as f32
}

/// `TerrainMeta.Denormalize` — each component is one store into a `float` local, so it narrows once.
pub(crate) fn denormalize(terrain: &Terrain, n: Vec3) -> Vec3 {
    v3(denormalize_x(terrain, n.x), denormalize_y(terrain, n.y), denormalize_z(terrain, n.z))
}

/// `HeightMapData.GetHeight01(normX, normZ)` over a raw `i16` height layer — see
/// `Sampler::height01_probed`, its caller with ulp probes.
pub(crate) fn height01_norm(height: &[i16], res: i32, norm_x: f32, norm_z: f32) -> f32 {
    let last = res - 1;
    let fx = norm_x as f64 * last as f64;
    let fz = norm_z as f64 * last as f64;
    let mut x = fx as i32;
    let mut z = fz as i32;
    let tx = crate::unity::clamp01((fx - x as f64) as f32) as f64;
    let tz = crate::unity::clamp01((fz - z as f64) as f32) as f64;
    x = clamp_int(x, 0, last);
    z = clamp_int(z, 0, last);

    let step_x = if fx < last as f64 { 1 } else { 0 };
    let step_z = if fz < last as f64 { res } else { 0 };
    let base = z * res + x;
    let at = |i: i32| (height[i as usize] as f32 * SHORT_2_FLOAT) as f64;

    let h00 = at(base);
    let h10 = at(base + step_x);
    let h01 = at(base + step_z);
    let h11 = at(base + step_z + step_x);

    // `num12` is the only float local in the game's expression, so it is the only place the wide
    // intermediate rounds — the upper row belongs to the return expression and does not. Measured:
    // narrowing both rows, or neither, misses where narrowing just this one is exact.
    let lower = ((h10 - h00) * tx + h00) as f32 as f64;
    (((h11 - h01) * tx + h01 - lower) * tz + lower) as f32
}

/// `TerrainMap.Index` — truncate, then clamp. Multiplies by `res`, not `res - 1`, unlike the
/// height map's bilinear sampler.
///
/// The C#'s `(int)(normalized * res)` truncates a *wide* product, a cast being none of Mono's four
/// narrowing points, so `(normalized as f64 * res as f64) as i32` is the literal transcription.
/// The narrow spelling agrees bit for bit only when `res` is a power of two
/// (`tests::the_two_index_spellings_agree_at_power_of_two_res`); the height map's res is `4097`,
/// where the narrow product rounds before it truncates and a corner just under a cell boundary
/// lands one cell out.
pub(crate) fn index(normalized: f32, res: i32) -> i32 {
    let value = (normalized as f64 * res as f64) as i32;
    clamp_int(value, 0, res - 1)
}

/// `TerrainMap.Coordinate` — the cell centre, in normalised map space. Not `i / (res - 1)`: getting
/// this wrong shifts every sample by half a cell.
///
/// Same power-of-two argument as [`index`]: the C# divides wide, but `res` is always a power of two
/// so both spellings are exact and equal. See `tests::coordinate_is_exact_at_power_of_two_res`.
pub(crate) fn coordinate(index: i32, res: i32) -> f32 {
    ((index as f64 + 0.5) / res as f64) as f32
}
