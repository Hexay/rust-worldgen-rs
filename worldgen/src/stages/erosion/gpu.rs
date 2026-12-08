//! The 512 iterations on a CUDA device: upload once, iterate on device, download once.
//!
//! Bit-exact against the CPU kernels, which is the claim `worldgen-lab erosion --erosion diff`
//! tests per iteration and per array. See docs/perf/PERF-EROSION.md "GPU erosion". Setup
//! (`prepare_height`, `calc_min_height`, the freeze masks) and quantisation stay on the CPU.

mod device;
mod source;

use crate::math::mathx::Trig;

use super::diagnostics::hash_floats;
use super::iterate::{Frame, Observed, State};
use super::{Input, Quirks, ITERATIONS};
use device::{Device, Resident, Scalars};

/// Runs every iteration on the device, leaving `state.height` (and a materialised `state.angle`)
/// where the CPU loop would. Returns the device time of the iterations, in seconds — checkpoint
/// downloads included when traced.
///
/// An `Err` comes only before the upload, with `state` and `seen` untouched, so the caller can run
/// the CPU loop instead. After it the host copies are released (they are 600 MB at 4500), so a
/// device failure past that point panics.
pub(super) fn iterate_all(frame: &Frame, state: &mut State, seen: &mut Observed) -> Result<f64, String> {
    if let Some(why) = unsupported(frame.input) {
        return Err(why);
    }
    let device = Device::open()?;
    let r = upload(&device, frame, state)?;
    *state = State::allocate(Vec::new(), 0, false);
    let seconds = iterate_resident(&device, frame, r, state, seen)
        .unwrap_or_else(|why| panic!("GPU erosion failed after upload: {why}"));
    Ok(seconds)
}

fn iterate_resident(
    device: &Device,
    frame: &Frame,
    mut r: Resident,
    state: &mut State,
    seen: &mut Observed,
) -> Result<f64, String> {
    let scalars = Scalars {
        res: frame.res as u32,
        cell_area: frame.sim.cell_area,
        inv_cell_area: frame.sim.inv_cell_area,
        norm_y: frame.sim.norm_y,
        ocean_level: frame.sim.ocean_level,
        materialise: frame.materialise_angle,
    };
    let hash = frame.input.trace.hash;
    let mut buffer = if hash { vec![0f32; 1 << 22] } else { Vec::new() };
    let mut hashes = Vec::new();
    let start = device.event()?;
    for iteration in 0..ITERATIONS {
        // A traced run checkpoints between evaporate and the refill, as the CPU loop does.
        if hash || iteration == 0 {
            device.water(&scalars, &mut r, false, true)?;
        }
        device.flux(&scalars, &mut r)?;
        device.sweep(&scalars, &mut r)?;
        std::mem::swap(&mut r.sediment, &mut r.sediment_copy);
        std::mem::swap(&mut r.height, &mut r.height_dst);
        device.transport(&scalars, &mut r)?;
        device.water(&scalars, &mut r, true, !hash && iteration + 1 < ITERATIONS)?;
        if hash {
            hashes.push(checkpoint(device, &r, frame.materialise_angle, &mut buffer)?);
        }
    }
    let end = device.event()?;
    let seconds = f64::from(start.elapsed_ms(&end).map_err(|e| format!("elapsed: {e:?}"))?) / 1e3;

    state.height = device.download(&r.height)?;
    if frame.materialise_angle {
        state.angle = device.download(&r.angle)?;
    }
    seen.iteration_hashes.extend(hashes);
    Ok(seconds)
}

/// Why this run must stay on the CPU, if it must: the GPU carries only the shipped configuration and
/// none of the diagnostics.
fn unsupported(input: &Input) -> Option<String> {
    let q = input.quirks;
    let d = Quirks::default();
    let shipped =
        q.csum_pairs == d.csum_pairs && q.ftz == d.ftz && q.fma_flux == d.fma_flux && q.fma_water == d.fma_water;
    if input.trig != Trig::Burst {
        Some(format!("trig {:?} (the GPU carries only Burst)", input.trig))
    } else if !shipped {
        Some("non-default --quirks".to_string())
    } else if input.domains || input.activity || !input.trace.dump.is_empty() {
        Some("--domains/--activity/--dump-iters are CPU diagnostics".to_string())
    } else {
        None
    }
}

fn upload(device: &Device, frame: &Frame, state: &State) -> Result<Resident, String> {
    let (res, len) = (frame.res, frame.res * frame.res);
    let whole = vec![(0u32, res as u32); res];
    let flat = |cols: Option<&[(u32, u32)]>| -> Vec<u32> {
        cols.unwrap_or(&whole).iter().flat_map(|&(lo, hi)| [lo, hi]).collect()
    };
    let mut ocean = vec![0u8; len];
    for &i in frame.ocean {
        ocean[i as usize] = 1;
    }
    let zeros = vec![0f32; len];
    let angle = if frame.materialise_angle { &zeros[..] } else { &zeros[..1] };
    Ok(Resident {
        height: device.upload(&state.height)?,
        height_dst: device.upload(&state.height_dst)?,
        water: device.upload(&state.water)?,
        flux: device.upload(super::diagnostics::flatten(&state.flux))?,
        velocity: device.upload(super::diagnostics::flatten(&state.velocity))?,
        sediment: device.upload(&state.sediment)?,
        sediment_copy: device.upload(&state.sediment_copy)?,
        angle: device.upload(angle)?,
        min_height: device.upload(frame.min_height)?,
        ocean: device.upload(&ocean)?,
        active: device.upload(&flat(frame.active))?,
        wet: device.upload(&flat(frame.wet))?,
    })
}

/// The probe's six hashes, in `ARRAYS` order, over the arrays as they stand after `evaporate`.
fn checkpoint(device: &Device, r: &Resident, materialised: bool, buffer: &mut [f32]) -> Result<[u64; 6], String> {
    Ok([
        device.hash(&r.height, buffer)?,
        device.hash(&r.water, buffer)?,
        device.hash(&r.sediment, buffer)?,
        device.hash(&r.velocity, buffer)?,
        device.hash(&r.flux, buffer)?,
        if materialised { device.hash(&r.angle, buffer)? } else { hash_floats(&[]) },
    ])
}
