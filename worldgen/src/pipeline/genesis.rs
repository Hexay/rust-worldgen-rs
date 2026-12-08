//! The world before the first stage, and the one side input a trace-free run can synthesise.

use std::path::{Path, PathBuf};

use crate::terrain::context::Context;
use crate::terrain::Terrain;

/// The maps as the game has them before `GenerateHeight` runs.
///
/// Built rather than loaded: order 3 does not read its input, and every stage after it reads what
/// the stage before wrote. A genesis that came from a snapshot would make `generate` a chain walk
/// with extra steps.
///
/// **Every width and initial value here is measured, not assumed** — from
/// `1000-12345-alpha/snapshots/001-ProcessProceduralObjects-in`, the earliest boundary any capture
/// holds and the only family snapshotted with `MAPX_SNAPSHOT_FULL`:
///
/// | layer | bytes at size 1000 | initial |
/// |---|--:|---|
/// | height, water | 2 101 250 | 0 — `i16`, `height_len` |
/// | topology | 1 048 576 | 0 — `i32`, `splat_len` |
/// | biome | 1 310 720 | 0 — **five** channels per splat cell, not four |
/// | splat | 2 097 152 | 0 — eight channels |
/// | alpha, placement | 262 144 | alpha **255**, placement 0 |
///
/// Alpha is the one that is not zero, and the one worth stating: it starts fully opaque and stages
/// carve into it, so a zeroed alpha map is not a blank world but an inverted one.
pub(crate) fn world(size: u32, position_y: f32) -> Context {
    let terrain = Terrain::new(size, position_y);
    Context {
        height: vec![0; terrain.height_len()],
        topology: vec![0; terrain.splat_len()],
        biome: vec![0; terrain.splat_len() * 5].into(),
        splat: vec![0; terrain.splat_len() * 8],
        placement: Some(vec![false; terrain.splat_len()]),
        water: Some(vec![0; terrain.height_len()]),
        alpha: Some(vec![255; terrain.splat_len()]),
        terrain,
    }
}

/// A directory holding the one input a trace-free run can honestly synthesise, and its path.
///
/// Stages reach for capture data through `StageCtx::trace` and `StageCtx::input_dir`; under
/// `generate` both point here. Everything else a stage asks this directory for is absent, so the
/// stage fails with its own message naming the file — those failures are `generate`'s report.
///
/// `world.json` needs only `seed`: [`crate::stages::base_layers`]'s reader derives the axis angles
/// from it; the percentages are `Inputs::config`, never read from here. `biomeAxisAngle` is
/// deliberately NOT written — the reader cross-checks it against `seed::axis_angles` when present,
/// and writing a value derived from the same function would turn that check into a tautology.
///
/// `rules` decides *where* the directory goes, and that placement is the whole mechanism.
/// `monument::rules::locate` and `assetrules::locate` search beside and under the trace they are given,
/// so the work directory is created as a *sibling* of the rules trace, which is the arrangement both
/// searches already expect. Without it the directory lands in the temp directory and every rule
/// lookup fails, which is a legitimate way to run: it reports the rules dependency instead of
/// satisfying it.
pub(crate) fn work_dir(seed: u32, size: u32, schedule: &Path, rules: Option<&Path>) -> Result<PathBuf, String> {
    let work = work_path(seed, size, rules);
    let name = work.file_name().unwrap_or_default().to_string_lossy().into_owned();
    std::fs::create_dir_all(&work).map_err(|e| format!("{}: {e}", work.display()))?;
    let world = work.join("world.json");
    // `salt` is 1 on every capture in the corpus and the dungeon stages refuse without it. A literal
    // because nothing has ever generated a world with another value here.
    //
    // The procgen version is copied from the schedule trace, which is the build this run is
    // reproducing. Leaving it out makes every build-gated stage read "unknown" and default to the
    // newest build, so an older schedule would demand a newer footprint library and block stages.
    let procgen = crate::formats::runstate::vintage(schedule)
        .ok()
        .and_then(|v| v.procgen())
        .map_or(String::new(), |v| format!(",\n  \"seedIdentifier\": \"generate_{v}_{name}\""));
    let text = format!("{{\n  \"seed\": {seed},\n  \"size\": {size},\n  \"salt\": 1{procgen}\n}}\n");
    std::fs::write(&world, text).map_err(|e| format!("{}: {e}", world.display()))?;
    Ok(work)
}

/// Where [`work_dir`] puts `(seed, size)`'s directory.
pub(crate) fn work_path(seed: u32, size: u32, rules: Option<&Path>) -> PathBuf {
    let name = format!("mapx-generate-{size}-{seed}");
    match rules.and_then(Path::parent) {
        Some(collection) => collection.join(&name),
        None => std::env::temp_dir().join(&name),
    }
}
