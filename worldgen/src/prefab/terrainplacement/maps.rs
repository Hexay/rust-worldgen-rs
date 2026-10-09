//! The six terrain maps a `TerrainPlacement` writes, and the two per-cell cliff passes it triggers.
//!
//! Every setter here is reached from `World.SpawnPrefab`, i.e. **plain managed code** — hence
//! [`Eval::Mono`] on the splat writes and [`crate::math::mathx::float2short_mono`] rather than
//! [`crate::math::mathx::float2short`] on the height ones. `src` and `dst` alias on every `TerrainMap`
//! until someone calls `Push`, and nothing in the monument tier does, so a read-modify-write sees
//! its own earlier writes.

use crate::terrain::sample::{coordinate, Sampler};
use crate::unity::slerp;
use crate::terrain::splatmap::{self, byte2float, float2byte, Eval};
use crate::terrain::identity_terrain;
use crate::math::mathx::float2short_mono;
use crate::terrain::{Terrain, BIOME_CHANNELS, SPLAT_CHANNELS};
use crate::unity::{clamp01, lerp, smooth_step};
use crate::{math::mathx, unity};

/// `GenerateCliffTopology.filter` / `GenerateCliffSplat.filter` — both use 8389632.
const CLIFF_FILTER: i32 = 8389632;
const CLIFF: i32 = 2;
/// The splat channel both cliff passes key on: `GetSplat(normX, normZ, 8)`, channel 3.
const CLIFF_SPLAT: i32 = 8;

#[derive(Clone, Copy, Default)]
pub(crate) struct CliffReads {
    pub(crate) slope: f32,
    pub(crate) splat: f32,
}

pub(crate) struct Maps<'a> {
    pub(crate) terrain: &'a Terrain,
    /// A terrain whose normalisation is the identity, so [`Sampler::get_slope_norm`] can be handed
    /// the `normX`/`normZ` the cliff passes compute. See [`identity_terrain`].
    identity: Terrain,
    pub(crate) height: Vec<i16>,
    pub(crate) topology: Vec<i32>,
    pub(crate) biome: Vec<u8>,
    pub(crate) splat: Vec<u8>,
    pub(crate) alpha: Vec<u8>,
    /// The whole height chain per cell, when `MAPX_HEIGHT_TRACE` is set:
    /// `x, z, u, v, sampled half, value, weight, existing height01` — the blame table for a height
    /// residual, which can only name the term once every term is on disk. Written by
    /// [`super::mountain`] and by `Monument.ApplyHeight`.
    pub(crate) height_trace: Option<Vec<[f32; 8]>>,
    /// `Switches::wtl_exact` (`MAPX_WTL_EXACT`) — see [`super::apply::Frame::new`].
    pub(crate) exact_inverse: bool,
}

impl<'a> Maps<'a> {
    pub(crate) fn new(
        terrain: &'a Terrain,
        height: Vec<i16>,
        topology: Vec<i32>,
        biome: Vec<u8>,
        splat: Vec<u8>,
        alpha: Vec<u8>,
        switches: &crate::runtime::inputs::Switches,
        debug: &crate::runtime::inputs::Debug,
    ) -> Result<Self, String> {
        Ok(Maps {
            identity: identity_terrain(terrain)?,
            terrain,
            height,
            topology,
            biome,
            splat,
            alpha,
            height_trace: debug.height_trace.then(Vec::new),
            exact_inverse: switches.wtl_exact,
        })
    }

    pub(crate) fn height_res(&self) -> i32 {
        self.terrain.height_res
    }

    pub(crate) fn side_res(&self) -> i32 {
        self.terrain.splat_res
    }

    // ---- height ----

    /// `TerrainHeightMap.GetHeight01(int, int)`.
    pub(crate) fn height01(&self, x: i32, z: i32) -> f32 {
        mathx::short2float(self.height[(z * self.height_res() + x) as usize])
    }

    /// `SetHeight(int x, int z, float height)`.
    pub(crate) fn set_height(&mut self, x: i32, z: i32, height: f32) {
        let res = self.height_res();
        self.height[(z * res + x) as usize] = float2short_mono(height);
    }

    /// `SetHeight(int x, int z, float height, float opacity)` — smooth-stepped against the current
    /// value, which is what `Mountain.ApplyHeight` uses. `Monument.ApplyHeight` does its own
    /// `SmoothStep` and calls the three-argument form instead.
    pub(crate) fn set_height_opacity(&mut self, x: i32, z: i32, height: f32, opacity: f32) {
        let blended = smooth_step(self.height01(x, z), height, opacity);
        self.set_height(x, z, blended);
    }

    // ---- splat ----

    fn splat_at(&self, x: i32, z: i32, mask: i32) -> f32 {
        let res = self.side_res();
        let at = |channel: i32| self.splat[((channel * res + z) * res + x) as usize] as i32;
        if mask > 0 && mask & (mask - 1) == 0 {
            return byte2float(at(mask.trailing_zeros() as i32));
        }
        let mut total = 0;
        for channel in 0..SPLAT_CHANNELS as i32 {
            if (1 << channel) & mask != 0 {
                total += at(channel);
            }
        }
        clamp01(byte2float(total))
    }

    /// `TerrainSplatMap.SetSplatRaw`. The eight incoming weights are blended against the quantised
    /// map by `1 - opacity * saturate(sum)`; when that lands on zero and the opacity is one, the
    /// incoming weights are written outright instead.
    pub(crate) fn set_splat_raw(&mut self, x: i32, z: i32, v1: [f32; 4], v2: [f32; 4], opacity: f32) {
        if opacity == 0.0 {
            return;
        }
        let weights = [v1[0], v1[1], v1[2], v1[3], v2[0], v2[1], v2[2], v2[3]];
        let sum = clamp01(weights.iter().fold(0.0f64, |a, &w| a + w as f64) as f32);
        if sum == 0.0 {
            return;
        }
        let keep = (1.0 - opacity as f64 * sum as f64) as f32;
        let res = self.side_res();
        for (channel, &weight) in weights.iter().enumerate() {
            let at = (channel as i32 * res + z) * res + x;
            self.splat[at as usize] = if keep == 0.0 && opacity == 1.0 {
                float2byte(weight, Eval::Mono)
            } else {
                let old = byte2float(self.splat[at as usize] as i32);
                float2byte(
                    ((old as f64 * keep as f64) + (weight as f64 * opacity as f64)) as f32,
                    Eval::Mono,
                )
            };
        }
    }

    // ---- biome ----

    /// `TerrainBiomeMap.SetBiomeRaw`, the same shape as [`Self::set_splat_raw`] over five channels.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn set_biome_raw(&mut self, x: i32, z: i32, weights: [f32; BIOME_CHANNELS], opacity: f32) {
        if opacity == 0.0 {
            return;
        }
        let sum = clamp01(weights.iter().fold(0.0f64, |a, &w| a + w as f64) as f32);
        if sum == 0.0 {
            return;
        }
        let keep = (1.0 - opacity as f64 * sum as f64) as f32;
        let res = self.side_res();
        for (channel, &weight) in weights.iter().enumerate() {
            let at = ((channel as i32 * res + z) * res + x) as usize;
            self.biome[at] = if keep == 0.0 && opacity == 1.0 {
                float2byte(weight, Eval::Mono)
            } else {
                let old = byte2float(self.biome[at] as i32);
                float2byte(
                    ((old as f64 * keep as f64) + (weight as f64 * opacity as f64)) as f32,
                    Eval::Mono,
                )
            };
        }
    }

    // ---- alpha ----

    /// `TerrainAlphaMap.SetAlpha(int, int, float, float)` — `Mathf.Lerp`, not `SmoothStep`.
    pub(crate) fn set_alpha(&mut self, x: i32, z: i32, a: f32, opacity: f32) {
        let res = self.side_res();
        let at = (z * res + x) as usize;
        let blended = lerp(byte2float(self.alpha[at] as i32), a, opacity);
        self.alpha[at] = float2byte(blended, Eval::Mono);
    }

    // ---- topology ----

    pub(crate) fn topology(&self, x: i32, z: i32) -> i32 {
        self.topology[(z * self.side_res() + x) as usize]
    }

    pub(crate) fn add_topology(&mut self, x: i32, z: i32, mask: i32) {
        let res = self.side_res();
        self.topology[(z * res + x) as usize] |= mask;
    }

    pub(crate) fn remove_topology(&mut self, x: i32, z: i32, mask: i32) {
        let res = self.side_res();
        self.topology[(z * res + x) as usize] &= !mask;
    }

    // ---- the two cliff passes ----

    fn sampler(&self) -> Sampler<'_> {
        Sampler {
            terrain: &self.identity,
            height: &self.height,
            topology: &self.topology,
            biome: &self.biome,
            splat: &self.splat,
            placement: None,
            slerp: slerp::Model::default(),
            wide_normals: true,
            disc: Default::default(),
        }
    }

    /// `GenerateCliffTopology.Process(int x, int z)` — the **public** two-argument overload, which
    /// always clears `CLIFF` when the test fails. That is not the three-argument one the stage
    /// itself runs, which honours `KeepExisting`.
    pub(crate) fn cliff_topology(&mut self, x: i32, z: i32) {
        let read = self.cliff_reads(x, z);
        self.cliff_topology_from(x, z, read);
    }

    /// What the two cliff passes read at a splat cell: the slope and the cliff splat weight. Pure
    /// reads of the height and splat maps, so a caller whose pass writes neither may take them
    /// ahead of the writes, in parallel.
    pub(crate) fn cliff_reads(&self, x: i32, z: i32) -> CliffReads {
        let res = self.side_res();
        let (norm_x, norm_z) = (coordinate(x, res), coordinate(z, res));
        let sampler = self.sampler();
        CliffReads {
            slope: sampler.get_slope_norm(norm_x, norm_z),
            splat: sampler.get_splat_norm(norm_x, norm_z, CLIFF_SPLAT),
        }
    }

    /// [`Self::cliff_topology`] given its reads.
    pub(crate) fn cliff_topology_from(&mut self, x: i32, z: i32, read: CliffReads) {
        if self.topology(x, z) & CLIFF_FILTER != 0 {
            return;
        }
        if read.slope > 30.0 || read.splat > 0.4 {
            self.add_topology(x, z, CLIFF);
        } else {
            self.remove_topology(x, z, CLIFF);
        }
    }

    /// `GenerateCliffSplat.Process(int x, int z)`. Note it tests the slope only — no splat term —
    /// and writes through `SetSplat`, which rescales the other seven channels.
    pub(crate) fn cliff_splat(&mut self, x: i32, z: i32) {
        let slope = self.cliff_slope(x, z);
        self.cliff_splat_from(x, z, slope);
    }

    /// The slope [`Self::cliff_splat`] tests — a pure read of the height map.
    pub(crate) fn cliff_slope(&self, x: i32, z: i32) -> f32 {
        let res = self.side_res();
        self.sampler().get_slope_norm(coordinate(x, res), coordinate(z, res))
    }

    /// [`Self::cliff_splat`] given its slope.
    pub(crate) fn cliff_splat_from(&mut self, x: i32, z: i32, slope: f32) {
        let res = self.side_res();
        // `GetTopology(normX, normZ)` re-derives the cell from the coordinate it was just given;
        // `Index(Coordinate(i))` is exactly `i` at a power-of-two res, so read the cell directly.
        if self.topology(x, z) & CLIFF_FILTER != 0 {
            return;
        }
        if slope > 30.0 {
            let new_val = unity::inverse_lerp(30.0, 50.0, slope);
            let old_val = self.splat_at(x, z, CLIFF_SPLAT);
            splatmap::set_splat(
                &mut self.splat,
                SPLAT_CHANNELS,
                res as usize,
                x as usize,
                z as usize,
                CLIFF_SPLAT.trailing_zeros() as usize,
                old_val,
                new_val,
                Eval::Mono,
            );
        }
    }
}
