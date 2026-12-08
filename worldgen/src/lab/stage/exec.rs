//! One registry stage run against a loaded boundary — the stage under test, and the mesh stages
//! [`super::accumulate`] replays to feed `ProcessProceduralObjects`.

use std::path::Path;

use worldgen::formats::addprefab::Added;
use worldgen::terrain::context::Context;
use worldgen::runtime::inputs::{Debug, Inputs, Switches};
use worldgen::formats::json::Value;
use worldgen::unity::physx::Placed;
use worldgen::runtime::profile::Shared;
use worldgen::stagekit::{Handoff, StageCtx, StageOut};
use worldgen::stages::registry::StageImpl;
use worldgen::terrain::Terrain;

use super::super::args::Args;
use super::super::env::FromEnv;

/// Everything a run takes from the command line rather than from the boundary.
pub(super) struct Env {
    pub size: u32,
    pub position_y: f32,
    pub terrain: Terrain,
    pub par: worldgen::runtime::par::Par,
    pub profile: Shared,
    pub inputs: Inputs,
    pub switches: Switches,
    pub debug: Debug,
    pub world_seed: u32,
    pub claims: bool,
}

impl Env {
    /// `world_seed` is the trace's first `seedIn` (`World.Seed + 0`), as `chain` takes it.
    pub fn new(args: &Args, trace: &Path) -> Result<Env, String> {
        let world_seed = worldgen::pipeline::schedule::stage_records(trace)?[0].seed;
        if args.seed != 0 && args.seed != world_seed {
            return Err(format!("--seed {} disagrees with the trace's world seed {world_seed}", args.seed));
        }
        let mut inputs = Inputs::from_env(args);
        inputs.config = worldgen::formats::worldconfig::recorded(trace)?;
        inputs.overrides = worldgen::runtime::overrides::recorded(trace)?;
        Ok(Env {
            size: args.size,
            position_y: args.position_y,
            terrain: Terrain::new(args.size, args.position_y),
            // All cores, not `--threads`: a stage's chunking writes only its own index, so the
            // count cannot move a bit, and there is no reason to make the fast path opt-in.
            par: worldgen::runtime::par::Par::new(0),
            profile: worldgen::runtime::profile::Profile::shared(args.profile),
            inputs,
            switches: Switches::from_env(args),
            debug: Debug::from_env(args),
            world_seed,
            claims: args.claims,
        })
    }
}

/// One stage record's identity within the trace.
pub(super) struct Job<'a> {
    pub order: u32,
    pub class: &'a str,
    pub seed: u32,
    pub fields: &'a Value,
    pub input: &'a Context,
    pub input_dir: &'a Path,
    pub trace: &'a Path,
}

/// Prior spawns and mesh chunks; empty for every stage but `ProcessProceduralObjects`.
#[derive(Default)]
pub(super) struct Accumulated {
    pub spawns: Vec<Added>,
    pub procedural: Vec<Placed>,
}

pub(super) fn execute(stage: &StageImpl, env: &Env, job: &Job, accumulated: &Accumulated) -> Result<StageOut, String> {
    (stage.run)(&StageCtx {
        terrain: &env.terrain,
        seed: job.seed,
        world_seed: env.world_seed,
        claims: env.claims,
        order: job.order,
        class: job.class,
        input: job.input,
        fields: job.fields,
        input_dir: job.input_dir,
        trace: job.trace,
        par: env.par,
        profile: &env.profile,
        dll: &env.inputs.dll,
        inputs: &env.inputs,
        switches: &env.switches,
        debug: &env.debug,
        // One stage against its own boundary: paths come from the boundary's paths.json.
        paths: &[],
        spawns: &accumulated.spawns,
        procgen: &[],
        procedural: &accumulated.procedural,
        handoff: &Handoff::default(),
    })
}
