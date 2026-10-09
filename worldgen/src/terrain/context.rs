//! The terrain plus the three maps every layout stage samples, loaded once and lent out.
//!
//! A [`Sampler`] borrows all four, so something has to own them for longer than the sampler lives.
//! Holding them here is also what lets one load serve several samplers — and what a per-seed
//! generation loop reuses instead of re-reading per candidate.

use std::path::Path;

use crate::terrain::maps;
use crate::terrain::sample::Sampler;
use crate::unity::slerp;
use crate::terrain::Terrain;

pub struct Context {
    pub terrain: Terrain,
    pub height: Vec<i16>,
    pub topology: Vec<i32>,
    /// Shared: no stage writes it in place, so a placer's boundary lends it — see `stagekit::boundary`.
    pub biome: std::sync::Arc<Vec<u8>>,
    pub splat: Vec<u8>,
    /// Absent in traces captured before it was snapshotted, and legitimately absent before the rail
    /// and road stages write it — `GetBlocked` reads `false` either way.
    pub placement: Option<Vec<bool>>,
    /// Height-resolution i16, same shape as `height`. Only captured under `MAPX_SNAPSHOT_FULL=1`,
    /// which `-AllStages` sets — the cliff and decor placers read it.
    pub water: Option<Vec<i16>>,
    /// Splat-resolution bytes, same shape as `placement`. Also `MAPX_SNAPSHOT_FULL` only.
    pub alpha: Option<Vec<u8>>,
}

impl Context {
    /// `dir` is a single snapshot directory holding `height.bin`, `topology.bin`, `biome.bin` and
    /// `splat.bin`, optionally `placement.bin`.
    pub fn load(size: u32, position_y: f32, dir: &Path) -> Result<Self, String> {
        let fail = |name: &str, error: std::io::Error| format!("{}: {error}", dir.join(name).display());
        Ok(Context {
            terrain: Terrain::new(size, position_y),
            height: maps::read_i16(&dir.join("height.bin")).map_err(|e| fail("height.bin", e))?,
            topology: maps::read_i32(&dir.join("topology.bin")).map_err(|e| fail("topology.bin", e))?,
            biome: std::fs::read(dir.join("biome.bin")).map_err(|e| fail("biome.bin", e))?.into(),
            splat: std::fs::read(dir.join("splat.bin")).map_err(|e| fail("splat.bin", e))?,
            placement: std::fs::read(dir.join("placement.bin"))
                .ok()
                .map(|bytes| bytes.into_iter().map(|b| b != 0).collect()),
            water: maps::read_i16(&dir.join("water.bin")).ok(),
            alpha: std::fs::read(dir.join("alpha.bin")).ok(),
        })
    }

    pub fn sampler(&self, slerp: slerp::Model, wide_normals: bool) -> Sampler<'_> {
        Sampler {
            terrain: &self.terrain,
            height: &self.height,
            topology: &self.topology,
            biome: &self.biome,
            splat: &self.splat,
            placement: self.placement.as_deref(),
            slerp,
            wide_normals,
            disc: Default::default(),
        }
    }
}
