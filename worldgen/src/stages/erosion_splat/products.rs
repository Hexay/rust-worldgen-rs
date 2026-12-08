//! Erosion's `(delta, angle)` hand-off, re-derived from the trace and cached on disk.

use std::path::{Path, PathBuf};

use crate::formats::le;
use crate::formats::snapshots::snapshot_dir;
use crate::math::mathx;
use crate::stages::erosion;
use crate::stagekit::StageCtx;
use crate::terrain::maps;

/// Re-runs erosion from its own boundary in the same trace, returning `(delta, angle)`.
///
/// 512 iterations over the full height map is minutes of work, and the answer depends only on the
/// snapshot, so it is cached under the system temp directory keyed by the input's own bytes.
pub(super) fn erosion_products(ctx: &StageCtx, res: usize) -> Result<(Vec<f32>, Vec<f32>), String> {
    let snapshots = ctx.trace.join("snapshots");
    let dir = match snapshot_dir(&snapshots, "GenerateErosion-in") {
        Some(dir) => dir,
        // No capture to re-derive from, so take what `GenerateErosion` handed on in this walk. Still
        // an error if erosion did not run: "the stage before me never ran" must not read as "this
        // world has no erosion".
        None => {
            // Zeros are exactly erosion's angle map as this stage reads it — see `Handoff::erosion_delta`.
            return ctx.handoff.erosion_delta.as_ref().map(|delta| (delta.clone(), vec![0f32; res * res])).ok_or_else(|| {
                format!(
                    "no GenerateErosion-in snapshot in {} and GenerateErosion has not run in this \
                     walk — this stage reads the delta and angle maps that stage produces",
                    snapshots.display()
                )
            })
        }
    };
    let height = maps::read_i16(&dir.join("height.bin")).map_err(|e| format!("{e}"))?;
    let topology = maps::read_i32(&dir.join("topology.bin")).map_err(|e| format!("{e}"))?;
    if height.len() != res * res {
        return Err(format!("{}: height is {} cells, expected {}", dir.display(), height.len(), res * res));
    }

    let cache = cache_path(ctx.terrain.size, &height, &topology);
    if let Some((delta, angle)) = read_cache(&cache, res * res) {
        return Ok((delta, angle));
    }

    let eroded = erosion::run(&erosion::Input {
        height: &height,
        topology: &topology,
        terrain: ctx.terrain,
        ocean_level: 0.0,
        trig: mathx::Trig::Burst,
        // The driver's setting — see the note on `erosion::stage`. This one is behind the content
        // cache above, so it usually does not run at all, but when it does it is a second full
        // 512-iteration simulation and takes whatever the first one was told to take.
        par: ctx.par,
        trace: erosion::Trace::default(),
        quirks: erosion::Quirks::default(),
        profile: false,
        domains: false,
        activity: false,
        freeze: None,
        keep: erosion::Keep::ALL,
        backend: erosion::Backend::from_env(),
    });

    let delta = eroded.delta.expect("Keep::ALL asked for delta");
    let angle = eroded.angle.expect("Keep::ALL asked for angle");
    write_cache(&cache, &delta, &angle);
    Ok((delta, angle))
}

fn cache_path(size: u32, height: &[i16], topology: &[i32]) -> PathBuf {
    let mut hash = 14695981039346656037u64;
    let mut mix = |word: u64| {
        hash ^= word;
        hash = hash.wrapping_mul(1099511628211);
    };
    for value in height {
        mix(*value as u16 as u64);
    }
    for value in topology {
        mix(*value as u32 as u64);
    }
    std::env::temp_dir().join(format!("mapx-erosion-{size}-{hash:016x}.bin"))
}

fn read_cache(path: &Path, len: usize) -> Option<(Vec<f32>, Vec<f32>)> {
    let bytes = std::fs::read(path).ok()?;
    if bytes.len() != len * 8 {
        return None;
    }
    let floats: Vec<f32> = le::values(&bytes, f32::from_le_bytes).collect();
    let (delta, angle) = floats.split_at(len);
    Some((delta.to_vec(), angle.to_vec()))
}

fn write_cache(path: &Path, delta: &[f32], angle: &[f32]) {
    let bytes: Vec<u8> =
        delta.iter().chain(angle).flat_map(|value| value.to_le_bytes()).collect();
    let _ = std::fs::write(path, bytes);
}
