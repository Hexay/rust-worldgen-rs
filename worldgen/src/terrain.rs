//! Terrain geometry the native generators are handed. All of it comes from `TerrainGenerator`
//! and `TerrainMeta.Init`, not from the .map file — see docs/spec/PORT-SPEC.md §5.

pub mod context;
pub mod flags;
pub(crate) mod imageprocessing;
pub mod maps;
pub mod native;
pub mod sample;
pub(crate) mod splatmap;
pub(crate) mod waterlevel;
pub(crate) mod worldspacegrid;

// The FFI vector and the layout stages' vector are the same repr(C) type — see unity.rs.
pub(crate) use crate::unity::Vec3 as Vector3;

#[derive(Debug)]
pub struct Terrain {
    pub(crate) size: u32,
    pub position: Vector3,
    pub extent: Vector3,
    pub height_res: i32,
    pub splat_res: i32,
    /// Set only on [`identity_terrain`], where no `extent.y` reproduces normY.
    pub(crate) norm_y_pin: Option<f32>,
}

pub(crate) const BIOME_CHANNELS: usize = 5;
pub(crate) const SPLAT_CHANNELS: usize = 8;

/// The terrain box is 1000 m tall and centred on y=0 regardless of world size — confirmed by
/// `traces/*/terrain.json`. Nothing in the .map file records it.
pub const POSITION_Y: f32 = -500.0;
pub(crate) const EXTENT_Y: f32 = 1000.0;

impl Terrain {
    pub fn new(size: u32, position_y: f32) -> Self {
        let half = -(size as f32) * 0.5;
        Terrain {
            size,
            position: Vector3 { x: half, y: position_y, z: half },
            extent: Vector3 { x: size as f32, y: EXTENT_Y, z: size as f32 },
            height_res: height_res(size),
            splat_res: splat_res(size),
            norm_y_pin: None,
        }
    }

    /// `TerrainHeightMap.normY` — the vertical scale a height-map gradient is measured against.
    pub fn norm_y(&self) -> f32 {
        self.norm_y_pin.unwrap_or(self.extent.x / self.extent.y / self.height_res as f32)
    }

    /// `TerrainMeta.OneOverSize.x`.
    pub fn one_over_size_x(&self) -> f32 {
        1.0 / self.extent.x
    }

    /// `TerrainMeta.OneOverSize.y`.
    ///
    /// **An `f32`, and that is the whole point of it having a name.** `OneOverSize` is a `Vector3`
    /// field set once by `TerrainMeta.Init` from `Size.Inverse()`, which is `1f / v.y` — so the
    /// reciprocal is rounded to `f32` before any `NormalizeY` multiplies by it. Dividing by
    /// `extent.y` in `f64` instead gives the exact reciprocal, which at size 1000 is 4.75e-11 SMALLER
    /// than the stored `0.001f`: every normalised height comes out about half an ulp low, and the
    /// cells whose `Float2Short` sits within half a step of a boundary store one short too few.
    pub(crate) fn one_over_size_y(&self) -> f32 {
        1.0 / self.extent.y
    }

    pub fn height_len(&self) -> usize {
        (self.height_res * self.height_res) as usize
    }

    pub fn splat_len(&self) -> usize {
        (self.splat_res * self.splat_res) as usize
    }
}

/// A terrain whose `NormalizeX`/`NormalizeZ` are the identity, so `Sampler::get_normal` can be
/// handed the `normX`/`normZ` the C# passes straight to `GetNormal(float, float)`.
///
/// The alternative — recovering a world coordinate that normalises back to a given `normX` — is
/// not merely awkward, it is impossible: at size 4500 the world coordinates near the edge are
/// 2.4e-4 apart while the normalised values there are 2.9e-11 apart, so almost every cell centre
/// has no world coordinate at all. Removing the mapping is the only way to reuse the calibrated
/// `GetNormal` rather than transcribe a second one.
///
/// `position.x = 0` and `extent.x = 1` make `((w - 0) * (1/1))` exact for every `w`. That leaves
/// `normY = extent.x / extent.y / height_res` to repair, which fixes `extent.y` to the float whose
/// reciprocal is the real `extent.x / extent.y`; the reciprocal is not exact, so it is searched
/// for and then checked. `get_splat_norm` reads only `splat_res`, which is copied across.
pub(crate) fn identity_terrain(real: &Terrain) -> Result<Terrain, String> {
    let want = real.extent.x / real.extent.y;
    let base = 1.0f32 / want;
    // At 3500 no float reciprocates to 3.5 and none reproduces normY either, so normY is pinned instead.
    let exact = (-64..=64).map(|n| crate::math::ulp::nudge(base, n)).find(|&candidate| 1.0f32 / candidate == want);

    let terrain = Terrain {
        size: real.size,
        position: Vector3 { x: 0.0, y: real.position.y, z: 0.0 },
        extent: Vector3 { x: 1.0, y: exact.unwrap_or(base), z: 1.0 },
        height_res: real.height_res,
        splat_res: real.splat_res,
        norm_y_pin: if exact.is_some() { None } else { Some(real.norm_y()) },
    };
    if terrain.norm_y() != real.norm_y() || terrain.one_over_size_x() != 1.0 {
        return Err(format!(
            "identity terrain does not reproduce normY: {} vs {}",
            terrain.norm_y(),
            real.norm_y()
        ));
    }
    Ok(terrain)
}

/// `TerrainGenerator.GetHeightMapRes` — nearest power of two, not next: 4500 rounds down to 4096.
fn height_res(size: u32) -> i32 {
    closest_pow2(size as i32).min(4096) + 1
}

/// `TerrainGenerator.GetSplatMapRes`. Also the biome, topology and alpha resolution — all three
/// take `terrainData.alphamapResolution`.
fn splat_res(size: u32) -> i32 {
    next_pow2((size as f32 * 0.5) as i32).min(2048)
}

fn next_pow2(value: i32) -> i32 {
    let mut result = 1;
    while result < value {
        result <<= 1;
    }
    result
}

/// `Mathf.ClosestPowerOfTwo`: ties and the general case both resolve by comparing ratios the way
/// Unity does — the lower power wins unless the value is closer to the upper one.
fn closest_pow2(value: i32) -> i32 {
    let upper = next_pow2(value);
    let lower = if upper > 1 { upper >> 1 } else { 1 };
    if upper - value < value - lower {
        upper
    } else {
        lower
    }
}

#[cfg(test)]
mod tests;
