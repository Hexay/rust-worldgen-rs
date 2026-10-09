//! One of the 512 iterations: the per-iteration job chain and the probe's checkpoint.

use crate::runtime::domain::Domain;
use crate::runtime::profile::Profile;

use super::diagnostics::{flatten, hash_floats, measure_activity};
use super::kernels::{self, transport_domain};
use super::passes::{copy_back, flux_to_erode_sweep, transport_pass, Sim};
use super::water::{evaporate, fill_ocean, rain, turnover, OceanRuns};
use super::{Activity, Input, BAND_ROWS, ITERATIONS};

/// The maps an iteration reads and writes.
pub(super) struct State {
    pub(super) height: Vec<f32>,
    pub(super) height_dst: Vec<f32>,
    pub(super) water: Vec<f32>,
    pub(super) flux: Vec<[f32; 4]>,
    pub(super) velocity: Vec<[f32; 2]>,
    pub(super) sediment: Vec<f32>,
    pub(super) sediment_copy: Vec<f32>,
    /// Empty unless materialised — see `run`.
    pub(super) angle: Vec<f32>,
}

impl State {
    pub(super) fn allocate(height: Vec<f32>, len: usize, materialise_angle: bool) -> State {
        let height_dst = height.clone();

        let water = vec![0f32; len];
        let flux = vec![[0f32; 4]; len];
        let velocity = vec![[0f32; 2]; len];
        let sediment = vec![0f32; len];
        let sediment_copy = vec![0f32; len];

        let angle = if materialise_angle { vec![0f32; len] } else { Vec::new() };
        State { height, height_dst, water, flux, velocity, sediment, sediment_copy, angle }
    }
}

/// What the diagnostics switches collect across the iterations.
pub(super) struct Observed {
    pub(super) domains: Option<[Domain; 4]>,
    pub(super) hops: [u64; kernels::HOPS],
    pub(super) band_hops: Vec<f32>,
    pub(super) activity: Vec<Activity>,
    pub(super) iteration_hashes: Vec<[u64; 6]>,
    pub(super) iteration_dumps: Vec<(usize, [Vec<f32>; 4])>,
}

impl Observed {
    pub(super) fn new(domains: bool) -> Observed {
        let domains = domains.then(|| {
            [
                Domain::new("transport sx"),
                Domain::new("transport sz"),
                Domain::new("transport dx"),
                Domain::new("transport dz"),
            ]
        });
        let hops = [0u64; kernels::HOPS];
        let band_hops = Vec::new();
        let activity = Vec::new();

        let iteration_hashes = Vec::new();
        let iteration_dumps = Vec::new();
        Observed { domains, hops, band_hops, activity, iteration_hashes, iteration_dumps }
    }
}

/// What the profile is told each pass processed and streamed.
#[derive(Clone, Copy)]
pub(super) struct Traffic {
    // Every per-cell pass reports `cells`, which is what gives the profile its ns/elem column —
    // the number that says whether a pass is vectorised. `fill ocean` walks the ocean list, not
    // the grid, so it reports its own length.
    pub(super) cells: u64,
    // A frozen line is never entered, so the freeze scales the two big passes' declared traffic as
    // well as their time — without this the `of ceil` column reads the win as a bandwidth that the
    // machine does not have.
    // `rain`, `evaporate` and `fill_ocean` still walk the whole map, so only the two passes the
    // freeze narrows take it.
    pub(super) live: f64,
    pub(super) ocean_bytes: u64,
}

impl Traffic {
    // Bytes streamed per pass, declared as a count of f32 maps: `r` reads it once, `w` writes it,
    // `rmw` does both. A 4-wide map counts 4. See `Profile::time_moving` for why the neighbour
    // reads of a stencil pass are not counted.
    fn maps(&self, n: u64) -> u64 {
        n * self.cells * std::mem::size_of::<f32>() as u64
    }

    fn live_maps(&self, n: u64) -> u64 {
        (self.maps(n) as f64 * self.live) as u64
    }
}

/// Everything an iteration reads that no iteration changes.
pub(super) struct Frame<'a> {
    pub(super) input: &'a Input<'a>,
    pub(super) sim: &'a Sim,
    pub(super) res: usize,
    pub(super) min_height: &'a [f32],
    pub(super) active: Option<&'a [(u32, u32)]>,
    pub(super) wet: Option<&'a [(u32, u32)]>,
    pub(super) ocean: &'a [u32],
    pub(super) runs: Option<OceanRuns>,
    pub(super) materialise_angle: bool,
    pub(super) traffic: Traffic,
}

pub(super) fn iterate(
    frame: &Frame,
    profile: &mut Profile,
    iteration: usize,
    state: &mut State,
    seen: &mut Observed,
) {
    let Frame { input, sim, res, min_height, active, wet, ocean, ref runs, materialise_angle, traffic } = *frame;
    let Traffic { cells, ocean_bytes, .. } = traffic;
    match runs {
        None => {
            // Walks the ocean list, so it moves with the list length rather than the map size.
            profile.time_moving("fill ocean", ocean.len() as u64, ocean_bytes, || {
                fill_ocean(sim, &mut state.water, ocean, &state.height)
            });
            profile.time_moving("rain", cells, traffic.live_maps(2), || rain(sim, &mut state.water, wet));
        }
        Some(runs) if iteration == 0 => profile.time_moving("water turnover", cells, traffic.live_maps(2), || {
            turnover(sim, &mut state.water, &state.height, runs, wet, false, true)
        }),
        Some(_) => {}
    }

    // One row of the sweep reads height, water, min_height; writes flux(x4), sediment,
    // height_dst; and read-modify-writes water and velocity(x2). What the three fusions remove,
    // and why none of it can be declared here: `adjust water`'s read of flux (4 maps),
    // `erode`'s reads of water (1) and velocity (2), and the angle map entirely — every one of
    // them comes back out of L2 the same row that wrote it. Only a materialising run still pays
    // the angle write. The flux and velocity WRITES are not removable, because both are
    // accumulators that have to survive to the next iteration.
    //
    // The four jobs interleave per row and cannot be timed apart without timing every row.
    let sweep = traffic.live_maps(1 + 1 + 4 + 4 + 2 + 4 + 1 + 1 + 1)
        + if materialise_angle { traffic.maps(1) } else { 0 };
    profile.time_moving("flux + adjust + angles + erode", cells, sweep, || {
        flux_to_erode_sweep(
            sim,
            &mut state.flux,
            &mut state.water,
            &mut state.velocity,
            &mut state.sediment,
            &mut state.height_dst,
            min_height,
            &state.height,
            materialise_angle.then_some(state.angle.as_mut_slice()),
            active,
        )
    });
    // Before `copy_back`, which is where the two height buffers stop being (in, out).
    if input.activity {
        seen.activity.push(measure_activity(&state.height, &state.height_dst, res));
    }
    // Two pointer swaps — it moves no map at all, which is the point of it (#11).
    profile.time_moving("copy back", cells, 0, || {
        copy_back(&mut state.sediment_copy, &mut state.sediment, &mut state.height, &mut state.height_dst)
    });
    // Velocity is final for this iteration once `adjust water` has run, so this sees exactly
    // the values the transport pass below is about to cast.
    if let Some(domains) = seen.domains.as_mut() {
        transport_domain(domains, &mut seen.hops, &state.velocity, res);
        kernels::band_hops(&mut seen.band_hops, BAND_ROWS, &state.velocity, res);
    }
    // r sediment_copy, r velocity(x2), w sediment. The gather is the whole map's worth of
    // sediment_copy however scattered the reads land, so it counts once.
    profile.time_moving("transport", cells, traffic.live_maps(1 + 2 + 1), || {
        transport_pass(sim, &mut state.sediment, &state.sediment_copy, &state.velocity, active)
    });
    match runs {
        None => profile.time_moving("evaporate", cells, traffic.live_maps(2), || {
            evaporate(sim, &mut state.water, wet)
        }),
        Some(runs) => profile.time_moving("water turnover", cells, traffic.live_maps(2) + ocean_bytes, || {
            turnover(sim, &mut state.water, &state.height, runs, wet, true, iteration + 1 < ITERATIONS)
        }),
    }

    record_checkpoint(input, iteration, state, seen);
}

fn record_checkpoint(input: &Input, iteration: usize, state: &State, seen: &mut Observed) {
    // The probe checkpoints at exactly this point: after evaporation, with the height array
    // already copied from dst back to src.
    if input.trace.hash {
        seen.iteration_hashes.push([
            hash_floats(&state.height),
            hash_floats(&state.water),
            hash_floats(&state.sediment),
            hash_floats(flatten(&state.velocity)),
            hash_floats(flatten(&state.flux)),
            hash_floats(&state.angle),
        ]);
    }
    if input.trace.dump.contains(&iteration) {
        seen.iteration_dumps.push((
            iteration,
            [
                state.height.clone(),
                state.water.clone(),
                state.angle.clone(),
                flatten(&state.flux).to_vec(),
            ],
        ));
    }
}
