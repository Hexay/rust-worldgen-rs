//! `ProcessProceduralObjects` replayed alone: the two inputs it takes from earlier stages, rebuilt
//! from the trace.
//!
//! `generate` threads both as accumulators (`pipeline::walk`); a single-stage replay has neither.
//! Both are in a `-Full` capture:
//! - **spawns** — `prefabs.json` is every `World.AddPrefab` in call order (`addprefab::read`); the
//!   ones before order N are the first Σ `addPrefab` over the logical stage records below N.
//! - **mesh chunks** — the mesh stages re-run on their own `-in` boundary, each chunk stamped with
//!   the spawn count at its order, as `walk`'s `fold` stamps it.

use std::path::Path;

use worldgen::terrain::context::Context;
use worldgen::pipeline::schedule;
use worldgen::stagekit::UNTESTABLE;
use worldgen::stages::registry;

use super::exec::{execute, Accumulated, Env, Job};
use super::lookup::boundary;

/// What `ProcessProceduralObjects` can claim — see `proc_objects::run`.
const LAYERS: [&str; 4] = ["height", "water", "topology", "alpha"];

pub(super) fn needed(class: &str) -> bool {
    class == registry::PROCEDURAL_OBJECTS
}

/// The spawns and mesh chunks registered before `order`. `Err` starting with [`UNTESTABLE`] when the
/// trace lacks an input; any other `Err` is a mesh stage the port failed to run.
pub(super) fn before(env: &Env, trace: &Path, order: u32) -> Result<Accumulated, String> {
    let records = schedule::stage_records(trace).map_err(|e| format!("{UNTESTABLE}  {e}"))?;
    let spawns = schedule::captured_spawns_before(trace, &records, order).map_err(|e| format!("{UNTESTABLE}  {e}"))?;

    let mut procedural = Vec::new();
    for record in records.iter().filter(|r| r.order < order && registry::MESH_STAGES.contains(&r.class.as_str())) {
        let at = format!("{}@{}", record.class, record.order);
        let stage = registry::find(&record.class, record.description.as_deref())
            .ok_or_else(|| format!("{at} is not ported"))?;
        let (input_dir, _) = boundary(&trace.join("snapshots"), record.order, &record.class)
            .map_err(|e| format!("{UNTESTABLE}  {e}"))?;
        let input = Context::load(env.size, env.position_y, &input_dir).map_err(|e| format!("{UNTESTABLE}  {e}"))?;
        let job = Job {
            order: record.order,
            class: &record.class,
            seed: record.seed,
            fields: &record.fields,
            input: &input,
            input_dir: &input_dir,
            trace,
        };
        let out = execute(&stage, env, &job, &Accumulated::default()).map_err(|e| format!("{at}: {e}"))?;
        let stamp = schedule::spawns_before(&records, record.order);
        println!("  {at} replayed: {} mesh chunks after {stamp} spawns", out.procedural.len());
        procedural.extend(out.procedural.into_iter().map(|mut chunk| {
            chunk.spawns_before = stamp;
            chunk
        }));
    }
    println!("  {} spawns from prefabs.json, {} mesh chunks registered before order {order}", spawns.len(), procedural.len());
    Ok(Accumulated { spawns, procedural })
}

/// Nothing registered: `WorldSetup.ProceduralObjects` is empty, so the game's boundary must be
/// byte-identical — the first of the stage's two runs. A moved layer here is a fault the port cannot
/// see, so it fails; an identical one is reported VACUOUS, which `verify.ps1` grades SKIP.
pub(super) fn nothing_registered(input_dir: &Path, truth_dir: &Path, order: u32) -> usize {
    let moved: Vec<&str> = LAYERS
        .into_iter()
        .filter(|name| {
            let read = |dir: &Path| std::fs::read(dir.join(format!("{name}.bin"))).ok();
            read(input_dir) != read(truth_dir)
        })
        .collect();
    if moved.is_empty() {
        println!("VACUOUS  no spawn and no mesh chunk precede order {order}; height, water, topology and alpha are byte-identical across the boundary");
        return 0;
    }
    println!("  ERROR  nothing is registered before order {order}, yet the capture moved {}", moved.join(", "));
    1
}
