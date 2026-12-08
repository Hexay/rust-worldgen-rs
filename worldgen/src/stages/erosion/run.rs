//! The 512-iteration driver: allocation, freeze masks, the per-iteration job chain, quantisation.

use crate::math::mathx;
use crate::runtime::profile::Profile;

use super::diagnostics::frozen_stats;
use super::iterate::{iterate, Frame, Observed, State, Traffic};
use super::passes::Sim;
use super::prepare::{self, calc_min_height, prepare_height};
use super::water::OceanRuns;
use super::{Backend, Frozen, Input, Output, ITERATIONS};

/// Returns the eroded height map in the same `i16` encoding as the input.
pub fn run(input: &Input) -> Output {
    let res = input.terrain.height_res as usize;
    let len = res * res;
    assert_eq!(input.height.len(), len, "height map length does not match resolution");

    let position_y = input.terrain.position.y;
    let size_y = input.terrain.extent.y;

    let mut profile = Profile::new(input.profile);

    let (height, ocean) = profile.time("prepare map", || prepare_height(input));
    let min_height = profile.time("min height", || calc_min_height(&height, input, res));

    let original = input.keep.delta.then(|| height.clone());

    // The angle map is a per-iteration temporary: `angles` writes it, `erode` reads it, and nothing
    // carries it across an iteration. Fused, it lives in a one-row scratch instead — so the full
    // map is allocated only for the three things that read it from outside the loop.
    let materialise_angle = input.keep.angle || input.trace.hash || !input.trace.dump.is_empty();
    let mut state = State::allocate(height, len, materialise_angle);

    let sim = Sim::new(input, res);

    let (active, frozen) = active_columns_and_frozen_stats(input, &state.height, res);

    // One interval further out than the sweep's: the water a live cell reads. `fill_ocean` walks a
    // list rather than the grid, so it narrows by dropping indices instead of by clamping a row.
    let wet = active.as_ref().map(|a| prepare::water_columns(a, res));
    let ocean = ocean_within(ocean, wet.as_deref(), res);

    let mut seen = Observed::new(input.domains);

    let traffic = Traffic {
        cells: len as u64,
        live: frozen.map_or(1.0, |f| 1.0 - f.lines as f64 / f.total_lines as f64),
        ocean_bytes: ocean.len() as u64 * 2 * std::mem::size_of::<f32>() as u64,
    };
    // A traced run checkpoints `water` between `evaporate` and the next `fill_ocean`, so it keeps the
    // three passes apart — which also keeps the fixture test on the unfused path.
    let runs = (!input.trace.hash && input.trace.dump.is_empty()).then(|| OceanRuns::new(&ocean, res));
    let frame = Frame {
        input,
        sim: &sim,
        res,
        min_height: &min_height,
        active: active.as_deref(),
        wet: wet.as_deref(),
        ocean: &ocean,
        runs,
        materialise_angle,
        traffic,
    };
    let device_seconds = match input.backend {
        Backend::Gpu => match profile.time("gpu iterations", || gpu_iterations(&frame, &mut state, &mut seen)) {
            Ok(seconds) => Some(seconds),
            Err(why) => {
                crate::say_err!("erosion: running on the CPU: {why}");
                None
            }
        },
        Backend::Cpu => None,
    };
    if device_seconds.is_none() {
        for iteration in 0..ITERATIONS {
            iterate(&frame, &mut profile, iteration, &mut state, &mut seen);
        }
    }

    let delta = profile.time("delta height", || {
        original
            .map(|original| original.iter().zip(&state.height).map(|(b, a)| b - a).collect::<Vec<f32>>())
    });

    let one_over_size_y = 1.0 / size_y;
    let quantised = profile.time("quantise", || {
        state.height.iter().map(|h| mathx::float2short(one_over_size_y * (h - position_y))).collect()
    });

    Output {
        height: quantised,
        profile,
        domains: seen.domains.map(Vec::from).unwrap_or_default(),
        transport_hops: if input.domains { seen.hops.to_vec() } else { Vec::new() },
        activity: seen.activity,
        frozen,
        band_hops: seen.band_hops,
        height_metres: state.height,
        min_height,
        delta,
        angle: input.keep.angle.then_some(state.angle),
        iteration_hashes: seen.iteration_hashes,
        iteration_dumps: seen.iteration_dumps,
        device_seconds,
    }
}

#[cfg(feature = "gpu-cuda")]
fn gpu_iterations(frame: &Frame, state: &mut State, seen: &mut Observed) -> Result<f64, String> {
    super::gpu::iterate_all(frame, state, seen)
}

#[cfg(not(feature = "gpu-cuda"))]
fn gpu_iterations(_: &Frame, _: &mut State, _: &mut Observed) -> Result<f64, String> {
    Err("this build has no --features gpu-cuda".to_string())
}

fn active_columns_and_frozen_stats(
    input: &Input,
    height: &[f32],
    res: usize,
) -> (Option<Vec<(u32, u32)>>, Option<Frozen>) {
    let masks = input
        .freeze
        .map(|depth| prepare::active_columns(height, res, input.ocean_level, depth));
    let active = masks.as_ref().map(|(columns, _)| columns.clone());
    let mut frozen = active.as_ref().map(|a| frozen_stats(a, res, input.freeze.unwrap_or(0.0)));
    if let (Some(frozen), Some((columns, deep))) = (frozen.as_mut(), masks.as_ref()) {
        frozen.deep_cells = *deep;
        let weights: Vec<u64> =
            columns.iter().map(|&(lo, hi)| u64::from(hi.saturating_sub(lo))).collect();
        let live: Vec<f64> = input
            .par
            .weighted_bands(&weights, res)
            .iter()
            .map(|&(start, n)| {
                (start / res..(start + n) / res)
                    .map(|z| f64::from(columns[z].1 - columns[z].0))
                    .sum()
            })
            .collect();
        let mean = live.iter().sum::<f64>() / live.len() as f64;
        frozen.band_imbalance = live.iter().cloned().fold(0.0, f64::max) / mean.max(1.0);
    }
    (active, frozen)
}

/// The ocean list without the indices outside the `wet` columns.
fn ocean_within(ocean: Vec<u32>, wet: Option<&[(u32, u32)]>, res: usize) -> Vec<u32> {
    match wet {
        Some(wet) => ocean
            .into_iter()
            .filter(|&i| {
                let (z, x) = (i as usize / res, i as usize % res);
                x >= wet[z].0 as usize && x < wet[z].1 as usize
            })
            .collect(),
        None => ocean,
    }
}
