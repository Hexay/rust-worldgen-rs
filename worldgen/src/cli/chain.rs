//! `worldgen chain --trace DIR --size N` — run the ported stages back to back, each on the state
//! the previous one produced rather than on its own captured `-in` snapshot.
//!
//! This is the difference between replay and generation. `stage` proves a stage reproduces its
//! boundary *given the game's own inputs*; chaining asks whether the port's outputs are good enough
//! to be the next stage's inputs. Nothing else answers that — stages passing individually says
//! nothing about whether their errors compose.
//!
//! It is its own oracle. After every ported stage the chained state is compared against that
//! order's `-out` snapshot, so the run reports the first order that stops matching rather than a
//! single verdict at the end.
//!
//! With coverage short of every stage, the chain cannot be unbroken: an unported stage is patched from the
//! capture so the walk continues. Patches are counted and listed, because that count is exactly
//! what separates "generated" from "replayed" and it is the number that has to reach zero.
//!
//! The walk itself is [`worldgen::pipeline::Walk`]; this module is the scoring [`driver::Chain`].

use std::path::Path;

use worldgen::terrain::context::Context;
use worldgen::pipeline::schedule::{captured_spawns_before, stage_records};
use worldgen::pipeline::{Debug, Inputs, Record, Setup, Source, Switches, Walk};
use worldgen::terrain::Terrain;
use worldgen::formats::snapshots::snapshot_dir;

use super::args::Args;
use super::entry::fail;
use super::env::FromEnv;

mod driver;
mod emit;
mod profile;
mod score;

#[cfg(test)]
mod tests;

pub fn run(args: &Args) -> usize {
    let trace = match &args.trace {
        Some(trace) => trace.clone(),
        None => fail("chain needs --trace"),
    };
    let schedule = match stage_records(&trace) {
        Ok(records) => records,
        Err(message) => fail(&message),
    };
    let snapshots = trace.join("snapshots");
    let terrain = Terrain::new(args.size, args.position_y);
    // The first record's `seedIn` is `World.Seed + 0`. Defaulting to 0 instead mis-selects monuments
    // in `added`, which no layer row scores but `ProcessProceduralObjects` reads.
    let world_seed = schedule[0].seed;
    if args.seed != 0 && args.seed != world_seed {
        fail(&format!("--seed {} disagrees with the trace's world seed {world_seed}", args.seed));
    }

    // `--from` makes the walk resumable. A stage seeded from its own `-in` is exactly as honest as
    // one reached by walking there, since every patch re-seeds from the capture anyway — but the
    // chain below it is only as deep as the run, so a `--from` run proves less than a full one.
    let from = args.from.unwrap_or(0);
    let records: Vec<Record> = match stage_records(&trace) {
        Ok(records) => records.into_iter().filter(|record| record.order >= from).collect(),
        Err(message) => fail(&message),
    };
    let Some(first) = records.first() else { fail("no stage records in the trace at or after --from") };
    let chained = match seed_state(args, &snapshots, first) {
        Ok(context) => context,
        Err(message) => fail(&message),
    };
    let mut walk = Walk::new(chained);
    if args.from.is_some() {
        seed_from_capture(&mut walk, &trace, &schedule, first.order);
    }

    println!("chain  {} stages, size {}", records.len(), args.size);
    println!("  seeded from the -in snapshot at order {}", first.order);
    // Before the first result, not after the last: a missing capability turns a stage into a patch,
    // and a patched stage hands the next one the game's own state. That reads as "no drift".
    println!("  {}", worldgen::oracle::traceaudit::report(&trace).trim_end());
    println!();

    // Shared with the stages, so `--profile` also gets whatever internal split they declare. The
    // per-stage row says which stage to attack; this says which half of it.
    let profile = worldgen::runtime::profile::Profile::shared(args.profile);
    let (mut inputs, switches, debug) = (Inputs::from_env(args), Switches::from_env(args), Debug::from_env(args));
    inputs.config = worldgen::formats::worldconfig::recorded(&trace).unwrap_or_else(|e| fail(&e));
    inputs.overrides = worldgen::runtime::overrides::recorded(&trace).unwrap_or_else(|e| fail(&e));
    let setup = Setup {
        terrain: &terrain,
        world_seed,
        // One worker per core unless asked otherwise. The walk's default is latency, so `0` is right
        // for a single run — but a fleet wants serial erosion, which costs fewer CPU-seconds a map.
        par: worldgen::runtime::par::Par::new(if args.threads_given { args.threads } else { 0 }),
        profile: &profile,
        inputs: &inputs,
        switches: &switches,
        debug: &debug,
        source: Source::Captured { trace: trace.clone() },
    };
    let mut chain = driver::Chain::new(args, trace.clone(), &schedule);
    walk.run(&records, &setup, &mut chain);

    print!("{}", chain.chart.table(0.001));
    print!("{}", chain.chart.peaks(12));
    if profile.enabled() {
        print!("{}", profile.table());
        print!("{}", worldgen::stagekit::monument::rules::cost::table());
        print!("{}", worldgen::stagekit::placer::slice::cost::table());
    }
    let mut failures = summarise(args, &chain.tally, records.len());
    // `--truth` is the game's own .map for this seed and size; `--input` is already the genesis
    // override.
    if let Some(reference) = &args.truth {
        failures += emit::emit_map(walk, &trace, reference, args.out.as_deref());
    }
    failures
}

/// The verdict lines; returns the failure count.
fn summarise(args: &Args, tally: &driver::Tally, stages: usize) -> usize {
    let driver::Tally { chained, identity, unscored, patched, failures, .. } = *tally;
    if args.no_score {
        // Said plainly rather than left to be inferred from a wall of `unscored`: this run checked
        // nothing and its verdict is not evidence about the port. It exists to time generation.
        println!(
            "\n  --no-score: {} stages ran, {patched} patched from the capture, {failures} failed, \
             NOTHING COMPARED\n  this run is a timing measurement, not a result — \
             re-run without --no-score to score it",
            stages - patched - failures
        );
    } else {
        println!(
            "\n  {chained} chained and scored, {identity} identity boundaries, \
             {unscored} unscored, {patched} patched from the capture, {failures} failed"
        );
    }
    match &tally.first_drift {
        Some((order, class, what)) => {
            println!("  first drift at order {order} {class}: {what}");
            println!("  everything after that order is running on state the port got wrong");
        }
        None if failures == 0 && chained > 0 => {
            println!("  no drift: all {chained} scored stages matched their -out snapshot");
            // The chain is only as deep as the coverage. With most stages patched, a scored stage is
            // rarely more than a step or two downstream of captured state, so this says the port
            // composes over short runs — not that it can generate a world.
            println!("  {patched} of {stages} stages came from the capture, so composition is shallow");
        }
        None => {}
    }
    failures
}

/// What a `--from` walk skipped: the capture's spawns before `order`. Mesh chunks have no capture,
/// so a skipped mesh stage is named — `ProcessProceduralObjects` will then score against a short set.
fn seed_from_capture(walk: &mut Walk, trace: &Path, schedule: &[Record], order: u32) {
    match captured_spawns_before(trace, schedule, order) {
        Ok(spawns) => {
            println!("  --from: {} spawns before order {order} taken from prefabs.json", spawns.len());
            walk.prefabs = spawns;
        }
        Err(message) => println!("  --from: no spawns before order {order} ({message})"),
    }
    let skipped: Vec<String> = schedule
        .iter()
        .filter(|r| r.order < order && worldgen::stages::registry::MESH_STAGES.contains(&r.class.as_str()))
        .map(Record::label)
        .collect();
    if !skipped.is_empty() {
        println!("  --from skipped {}: ProcessProceduralObjects lacks their mesh chunks", skipped.join(", "));
    }
}

/// The world state the walk starts from — the first stage's `-in` boundary.
///
/// Not the base layers: starting there would fold "are the base layers right" into "does chaining
/// work", and those are separate questions with separate answers. `cost` already runs the trace-free
/// route from `(seed, size)`.
///
/// `--input` overrides it with any snapshot, which together with `--no-patch` is how the walk is
/// shown to be able to fail at all: seed it with a late snapshot and the early orders must go red.
/// A run that cannot be made to fail is not evidence when it passes — and every patch re-seeds from
/// the capture, so without `--no-patch` the poison is erased by the first one.
fn seed_state(args: &Args, snapshots: &Path, first: &Record) -> Result<Context, String> {
    if let Some(input) = &args.input {
        return Context::load(args.size, args.position_y, input);
    }
    let name = format!("{:03}-{}-in", first.order, first.class);
    let dir = snapshot_dir(snapshots, &name)
        .ok_or_else(|| format!("no {name} snapshot in {}", snapshots.display()))?;
    Context::load(args.size, args.position_y, &dir)
}
