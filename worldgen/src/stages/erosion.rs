//! `GenerateErosion.GridErosion` — a 512-iteration shallow-water hydraulic erosion sim.
//!
//! Ported from the 14 `GenerateErosionJobs` structs, all of which are
//! `[BurstCompile(FloatMode = FloatMode.Deterministic)]` — Facepunch asked Burst for reproducible
//! float math, which is what makes a bit-exact port plausible at all.
//!
//! The jobs are scheduled as one linear chain (each `dependsOn` overwrites the last), so running
//! the nine passes sequentially per iteration is equivalent. Two details that are not obvious from
//! the C#:
//!
//! - The stage takes a `seed` and never uses it. Erosion is a pure function of the height and
//!   topology maps.
//! - `AngleMap` is allocated `UninitializedMemory` and the edge rows are never written, yet
//!   `ErosionAndDepositionJob` reads them. It survives because border velocity is forced to zero,
//!   so the garbage is multiplied out. Zero-initialised here.

mod diagnostics;
#[cfg(feature = "gpu-cuda")]
mod gpu;
mod iterate;
mod kernels;
mod passes;
mod prepare;
mod run;
#[cfg(target_arch = "x86_64")]
mod simd;
pub(crate) mod stage;
mod water;

pub use diagnostics::{footprint, hash_floats};
pub use run::run;

/// Whether the `simd` kernels may run. The scalar kernels stay the reference implementation, so
/// their absence changes speed, never bits.
fn simd_available() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        simd::available()
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        false
    }
}

use crate::runtime::domain::Domain;
use crate::math::mathx::Trig;
use crate::runtime::par::Par;
use crate::runtime::profile::Profile;
use crate::terrain::Terrain;

const ITERATIONS: usize = 512;
const DT: f32 = 0.06;
const WATER_FILL_RATE: f32 = 0.04;
const EVAPORATION_RATE: f32 = 0.015;
const GRAVITY: f32 = 10.0;
const PIPE_LENGTH: f32 = 1.0;
const PIPE_AREA: f32 = 1.0;
const SEDIMENT_CAPACITY: f32 = 0.0015;
const DISSOLVE_RATE: f32 = 0.15;
const MIN_ANGLE: f32 = 0.01047198;

/// Topology bits consulted by `CalcMinHeightMapJob`. Named in `TerrainTopology`; kept as literals
/// because the masks are what the decompiled source states.
const TOPOLOGY_HARD_BLOCK: i32 = 0x14080;
const TOPOLOGY_SOFT_BLOCK: i32 = 0x3C198;

/// [`Input::freeze`]'s depth in the stage driver. 10 m scores the same time as 2 m and keeps more
/// distance from the shore; see docs/perf/PERF-EROSION.md §18.
pub(crate) const DEFAULT_FREEZE: f32 = 10.0;

pub struct Input<'a> {
    pub height: &'a [i16],
    pub topology: &'a [i32],
    pub terrain: &'a Terrain,
    pub ocean_level: f32,
    pub trig: Trig,
    pub par: Par,
    pub trace: Trace<'a>,
    pub quirks: Quirks,
    /// Accumulate per-pass wall time into `Output::profile`.
    pub profile: bool,
    /// Scan the arguments `transport` casts to `i32` into `Output::domains`. A whole extra pass per
    /// iteration, so it is a diagnostic run of its own and not something to leave on.
    pub domains: bool,
    /// Count what the sweep actually moved, into `Output::activity`. Same deal as `domains` — an
    /// extra comparison pass per iteration, for a diagnostic run.
    pub activity: bool,
    /// Skip the sweep and transport on deep ocean: the depth, in metres below `ocean_level`, a cell
    /// and its four neighbours must clear before the simulation stops computing it. See
    /// docs/perf/PERF-EROSION.md §18 — this changes the flux, velocity and water bits of the frozen region,
    /// so it is a claim about the height map and has to be scored against a trace, not assumed.
    pub freeze: Option<f32>,
    /// Which end-of-run products to materialise.
    pub keep: Keep,
    /// Where the 512 iterations run. Changes speed, never bits.
    pub backend: Backend,
}

/// Where the iteration loop runs. Setup and quantisation stay on the CPU either way.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Backend {
    #[default]
    Cpu,
    /// CUDA, with `--features gpu-cuda`. Falls back to `Cpu` with a warning when the build lacks
    /// the feature, no device loads, or the run asks for a diagnostic only the CPU kernels collect.
    Gpu,
}

impl Backend {
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "cpu" => Some(Backend::Cpu),
            "gpu" => Some(Backend::Gpu),
            _ => None,
        }
    }

    /// `MAPX_EROSION=gpu|cpu`; unset is `Cpu`. How `generate` and `chain` select the GPU.
    pub fn from_env() -> Self {
        match std::env::var("MAPX_EROSION") {
            Ok(name) => Backend::parse(&name)
                .unwrap_or_else(|| panic!("MAPX_EROSION={name}: want cpu or gpu")),
            Err(_) => Backend::Cpu,
        }
    }
}

/// End-of-run products a caller can decline. Nothing here changes a single bit of the simulation —
/// these are pure allocations, and at size 4500 each one is 67 MB.
///
/// A seed search reads the height map and nothing else, so it declines both; `GenerateErosionSplat`
/// runs 120 orders later and is the only consumer of `delta`.
#[derive(Clone, Copy)]
pub struct Keep {
    /// `Output::delta`, and with it the pre-erosion copy of the height map it is measured against.
    pub(crate) delta: bool,
    /// `Output::angle`. Fused, the loop needs only one row of it, so asking for the map is what
    /// makes the full 64 MB exist at all.
    pub(crate) angle: bool,
}

impl Keep {
    /// Everything a full pipeline run needs.
    pub const ALL: Keep = Keep { delta: true, angle: true };
    /// Only the eroded height map — what a candidate seed is judged on.
    pub const HEIGHT_ONLY: Keep = Keep { delta: false, angle: false };
}

/// Burst codegen choices that change the last bit but not the formula. Each is a switch so it can
/// be ablated against per-iteration ground truth rather than argued about; the defaults are the
/// settings that have been *measured* exact, and `--quirks no-<name>` turns one off to re-test it
/// after a game update.
#[derive(Clone, Copy)]
pub struct Quirks {
    /// `csum(float4)` as the pairwise `(x+y)+(z+w)` a SIMD horizontal add produces, not the
    /// left-to-right `((x+y)+z)+w` of Unity's C# source. Measured: the whole flux/water/velocity
    /// state is exact with this and 1-4 ulps out without it.
    pub(crate) csum_pairs: bool,
    /// Fuse `flux + 0.06 * pressure` into one FMA. Measured to change nothing — Burst does not
    /// contract that site — kept only as a switch.
    pub(crate) fma_flux: bool,
    /// Fuse `velocity + delta * DT` and `water + net * invCellArea`. Measured wrong: fusing these
    /// breaks water, so Burst rounds the product first.
    pub(crate) fma_water: bool,
    /// Flush denormal flux lanes to zero, as Burst's disabled-denormals codegen does.
    pub(crate) ftz: bool,
}

impl Default for Quirks {
    fn default() -> Self {
        Quirks { csum_pairs: true, ftz: true, fma_flux: false, fma_water: false }
    }
}

impl Quirks {
    pub fn parse(spec: &str) -> Result<Self, String> {
        let mut quirks = Quirks::default();
        for name in spec.split(',').map(str::trim).filter(|n| !n.is_empty()) {
            let (name, on) = match name.strip_prefix("no-") {
                Some(rest) => (rest, false),
                None => (name, true),
            };
            match name {
                "csum-pairs" => quirks.csum_pairs = on,
                "ftz" => quirks.ftz = on,
                "fma-flux" => quirks.fma_flux = on,
                "fma-water" => quirks.fma_water = on,
                other => return Err(format!("unknown quirk {other}")),
            }
        }
        Ok(quirks)
    }
}

/// Per-iteration checkpoints, matching what the probe's `ErosionTrace` records in-game. Comparing
/// the two locates the first iteration that diverged instead of only the final map.
#[derive(Default, Clone, Copy)]
pub struct Trace<'a> {
    pub hash: bool,
    pub dump: &'a [usize],
}

pub struct Output {
    pub height: Vec<i16>,
    /// Pre-quantisation heights in world metres. Kept so a diff can tell a one-ulp rounding
    /// difference apart from a cell where the simulation genuinely diverged.
    pub height_metres: Vec<f32>,
    pub min_height: Vec<f32>,
    /// `PopulateDeltaHeightJob` — pre-erosion minus post-erosion metres, the input
    /// `GenerateErosionSplat` reads out of `splatPaintingData` 120 orders later. `None` unless
    /// [`Keep::delta`] asked for it.
    pub(crate) delta: Option<Vec<f32>>,
    /// The final `AngleMap`, in radians. Its four edges are never written — the C# allocates it
    /// `UninitializedMemory` — and `GenerateErosionSplat` does not write them either, so it reads
    /// whatever is here. Zero, which its `< 3` degree test rejects.
    ///
    /// `None` unless [`Keep::angle`] asked for it: fused, the loop needs only one row.
    pub(crate) angle: Option<Vec<f32>>,
    /// One row per iteration, in `ARRAYS` order.
    pub iteration_hashes: Vec<[u64; 6]>,
    /// `(iteration, [height, water, angle, flux])` — the arrays the probe dumps, same order.
    pub iteration_dumps: Vec<(usize, [Vec<f32>; 4])>,
    /// Device time of the 512 iterations when they ran on the GPU; `None` when they ran on the CPU,
    /// which is how a caller that asked for [`Backend::Gpu`] learns it fell back.
    pub device_seconds: Option<f64>,
    /// Per-pass wall time summed over all 512 iterations. Empty unless `Input::profile`.
    pub profile: Profile,
    /// Observed range of the `transport` cast arguments. Empty unless `Input::domains`.
    pub domains: Vec<Domain>,
    /// `|DT * velocity.z|` bucketed by row distance — see [`kernels::transport_domain`]. Empty
    /// unless `Input::domains`.
    pub transport_hops: Vec<u64>,
    /// One row per iteration. Empty unless `Input::activity`.
    pub activity: Vec<Activity>,
    /// What [`Input::freeze`] took out of the walk. `None` unless it was set.
    pub frozen: Option<Frozen>,
    /// The worst row hop in each [`BAND_ROWS`]-row band, one value per band per iteration in band
    /// order. Empty unless `Input::domains`. See [`kernels::band_hops`].
    pub band_hops: Vec<f32>,
}

/// What [`Input::freeze`] took out of the walk, in the units the traffic model is written in.
///
/// `lines` counts 64-byte lines of a one-`f32`-per-cell map, because that is the granularity a skip
/// actually saves at: a frozen cell inside a line its neighbour still touches saves nothing.
#[derive(Clone, Copy, Default)]
pub struct Frozen {
    pub depth: f32,
    pub cells: u64,
    pub rows: u64,
    pub lines: u64,
    pub total_cells: u64,
    pub total_lines: u64,
    /// Cells that pass the depth test on their own. `cells` is what the one-interval-per-row form
    /// captures of it, so the gap is what a multi-run mask could still be worth.
    pub deep_cells: u64,
    /// Live cells in the busiest worker band, over the mean. The bands are equal in ROWS and the
    /// freeze makes rows unequal in work, so this is the factor the barrier waits for.
    pub band_imbalance: f64,
}

/// Cells per 64-byte line of an `f32` map — the width [`Frozen::lines`] and [`Activity`] count in.
const LINE: usize = 16;

/// The band height the quiet-band screen reports against — the candidate `B` of docs/perf/PERF-EROSION.md
/// §16, chosen so that a tile of `B + 2H` rows fits a 60 MB share of L3.
pub const BAND_ROWS: usize = 200;

/// The state arrays hashed per iteration, in the order `ErosionTrace.Checkpoint` writes them.
pub const ARRAYS: [&str; 6] = ["height", "water", "sediment", "velocity", "flux", "angle"];

/// What one iteration of the sweep left bit-identical.
///
/// **An upper bound on any region-skipping scheme, not an estimate of one.** A cell whose height
/// did not move can still be carrying water, sediment, velocity and flux that did, so every skip a
/// real implementation could take is inside this number.
#[derive(Clone, Copy, Default)]
pub struct Activity {
    pub inert_cells: u64,
    /// Whole 64-byte lines of an `f32` map — the granularity a skip is actually paid at: a line one
    /// live cell wide costs the same as a busy one.
    pub inert_lines: u64,
    pub inert_rows: u64,
    /// Bands of [`BAND_ROWS`], the granularity a worker actually chunks at — a skip finer than this
    /// buys no traffic because the rows share cache lines and a barrier.
    pub inert_bands: u64,
}

#[cfg(all(test, feature = "oracle"))]
mod tests;
