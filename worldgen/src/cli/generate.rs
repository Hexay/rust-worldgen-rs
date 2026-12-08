//! `worldgen generate --seed N --size N --schedule TRACE [--out FILE.map]` — the worker driver.
//!
//! Runs every ported stage in schedule order from `(seed, size)` with **no world capture** — see
//! [`worldgen::pipeline`]. That is the whole difference from [`super::chain`], which walks a capture
//! and scores each boundary against it: there is nothing here to score against, so a stage either
//! runs or says why it could not, and the summary is an inventory of what still ties the port to a
//! trace. Those refusals **are the output**: each one is a piece of `seed -> .map` that is not done,
//! reported per stage instead of guessed at. See docs/deploy/WORKER-PLAN.md for the gap list this measures.

use std::time::Duration;

use worldgen::pipeline::{self, Boundary, Driver, Failure, Flow, Generated, Outcome, Record, Walk};
use worldgen::postprocess::PostOps;

use super::args::Args;
use super::env::FromEnv;

mod dump;
mod progress;
mod settings;
mod snapshots;

pub use progress::REJECTED;
use progress::Progress;
use settings::Settings;

pub fn run(args: &Args) -> usize {
    let progress = Progress::new(args.search.progress);
    // Rejected settings fail here, not after the walk.
    let settings = settings::load(args, progress);
    if args.config.validate_only {
        println!("generate: settings accepted");
        progress.done(None);
        return 0;
    }
    let mut inputs = inputs(args, progress);
    inputs.config = settings.loaded.clone();
    inputs.overrides = settings.overrides.clone();
    let opts = pipeline::Options {
        position_y: args.position_y,
        threads: args.threads,
        profile: worldgen::runtime::profile::Profile::shared(args.profile),
        partial: args.partial,
        timestamp: args.timestamp.unwrap_or(0),
        switches: pipeline::Switches::from_env(args),
        debug: pipeline::Debug::from_env(args),
    };
    let preparing = std::time::Instant::now();
    let prepared = match pipeline::prepare(args.seed, args.size, &inputs) {
        Ok(prepared) => prepared,
        Err(message) => progress.fail(&message),
    };
    let prepare = preparing.elapsed();

    println!("generate  seed {} size {}  {} stages", args.seed, args.size, prepared.records.len());
    println!("  schedule {}", prepared.schedule.display());
    println!("  work     {}", prepared.work.display());
    println!("  no capture is read: every stage runs from the previous stage's output\n");

    let walk = std::time::Instant::now();
    let mut reporter = Reporter {
        args, progress, timings: Vec::new(), divergence: None, dump: dump::requested(),
        stages: prepared.records.len(),
    };
    let generated = prepared.run(&inputs, &opts, &mut reporter);

    summarise(&generated.outcomes);
    // The game is silent here too; the probe's audit fails such a capture.
    for i in inputs.overrides.unmatched_prefabs() {
        println!("  overrides: prefabs[{i}] ({}) patched no record", inputs.overrides.prefabs[i].path);
    }
    if args.profile {
        print_timings(&mut reporter.timings, walk.elapsed());
        println!("  prepare {:.2}s", prepare.as_secs_f64());
        print!("{}", opts.profile.table());
        print!("{}", worldgen::stagekit::monument::rules::cost::table());
        print!("{}", worldgen::stagekit::placer::slice::cost::table());
    }
    if let Some(first) = &reporter.divergence {
        println!("  first divergence: {first}");
    }
    carried(&generated.walk);
    emit(args, &inputs, generated, &opts, &settings, progress)
}

/// The class C ops (`--custom` or `--post`), applied to the finished world before it is encoded.
/// The catalog comes from every rules trace the run knows of, plus `--names`.
fn post(
    args: &Args, inputs: &pipeline::Inputs, ops: &PostOps, world: &mut worldgen::formats::mapfile::proto::WorldData,
) -> Result<Vec<String>, String> {
    if ops.is_noop() {
        return Ok(Vec::new());
    }
    let catalog = if ops.needs_catalog() {
        let mut rules: Vec<&std::path::Path> = Vec::new();
        for dir in [args.rules.as_deref(), inputs.rules.trace.as_deref(), inputs.rules.pin.as_deref(), inputs.schedule.as_deref()] {
            if let Some(dir) = dir.filter(|d| !rules.contains(d)) {
                rules.push(dir);
            }
        }
        worldgen::postprocess::Catalog::load(&rules, args.post.names())?
    } else {
        worldgen::postprocess::Catalog::default()
    };
    let applied = worldgen::postprocess::apply(world, ops, &catalog)?;
    for line in &applied {
        println!("  post: {line}");
    }
    Ok(applied)
}

/// The environment's inputs; without `--schedule`, the build's artefacts and bakes fill the rest —
/// and a missing one stops the run here, before any stage, rather than as a NEEDS row.
fn inputs(args: &Args, progress: Progress) -> pipeline::Inputs {
    let mut inputs = pipeline::Inputs::from_env(args);
    if args.schedule.is_some() {
        return inputs;
    }
    let (build, checks) = super::artefacts::fill(&mut inputs);
    if build.is_none() || checks.iter().any(|c| c.missing()) {
        super::doctor::print(&checks);
        progress.fail("\ngenerate: no --schedule trace, and this build's artefacts are incomplete — `worldgen doctor`");
    }
    inputs
}

/// Prints each row as the walk settles it, and holds what the summary needs afterwards.
struct Reporter<'a> {
    args: &'a Args,
    progress: Progress,
    timings: Vec<(String, Duration)>,
    // Reported once and then the walk continues: stopping at the first divergence truncates the
    // emitted map, and the schedule ends in a second topology tier.
    divergence: Option<String>,
    dump: Option<(std::path::PathBuf, Vec<u32>)>,
    stages: usize,
}

impl Driver for Reporter<'_> {
    fn boundary(&mut self, at: &Boundary) -> Flow {
        self.progress.stage(at);
        Flow::Continue
    }

    /// Only a refusal is ever reclassified, and only against the capture — a stage that RAN is
    /// scored on what it produced, and one the registry does not know stays `not ported`.
    fn failed(&mut self, record: &Record, failure: Failure, _walk: &mut Walk) -> Outcome {
        match snapshots::idle(self.args, record) {
            Some(evidence) => Outcome::Idle(format!("{evidence}; it refused because {failure}")),
            None => Outcome::Failed(failure.to_string()),
        }
    }

    fn end(&mut self, record: &Record, outcome: &Outcome, walk: &Walk, took: Duration) {
        self.timings.push((format!("{:>4} {}", record.order, record.class), took));
        report(record, outcome);
        if let Some((dir, _)) = self.dump.as_ref().filter(|(_, o)| o.contains(&record.order)) {
            let clock = dump::Clock {
                stage: self.timings.len(),
                total: self.stages,
                elapsed: self.timings.iter().map(|(_, took)| *took).sum(),
            };
            if let Err(e) = dump::write(dir, record, walk, &clock) {
                worldgen::say_err!("    boundary dump: {e}");
            }
        }
        if self.args.snapshots.is_some() && self.divergence.is_none() {
            if let Some(first) = snapshots::diverged(self.args, record, &walk.state, &walk.paths) {
                println!("    FIRST DIVERGENCE: {first}");
                println!(
                    "    every stage before this one matched the capture, so this stage's inputs \
                     or its own arithmetic are where the trace-free run leaves the game"
                );
                self.divergence = Some(format!("{} \"{}\": {first}", record.class,
                    record.description.as_deref().unwrap_or("")));
            }
        }
    }
}

/// Per-stage wall time, largest first. Includes the `--snapshots` divergence check's reads only via
/// the walk total, never a stage row, so a row is the stage's own cost.
fn print_timings(timings: &mut [(String, Duration)], walk: Duration) {
    timings.sort_by_key(|t| std::cmp::Reverse(t.1));
    let staged: Duration = timings.iter().map(|(_, t)| *t).sum();
    println!("\n  stage time, largest first");
    for (name, time) in timings.iter().take(40) {
        println!("  {name:<40} {:>9.1}ms  {:>5.1}%", time.as_secs_f64() * 1e3,
            time.as_secs_f64() * 100.0 / staged.as_secs_f64().max(1e-9));
    }
    println!("  stages {:.2}s, walk {:.2}s", staged.as_secs_f64(), walk.as_secs_f64());
}

fn report(record: &Record, outcome: &Outcome) {
    let label = record.label();
    match outcome {
        // The claim is printed, not just `ok`. A stage that ran and produced nothing is the failure
        // this driver exists to expose, and it looks identical to a good stage without this.
        Outcome::Ran(claim) if claim.is_empty() => println!("  {label:52}  ok"),
        Outcome::Ran(claim) => println!("  {label:52}  ok    {claim}"),
        Outcome::Unported => println!("  {label:52}  not ported"),
        Outcome::Idle(evidence) => println!("  {label:52}  idle  {evidence}"),
        Outcome::Failed(message) => println!("  {label:52}  NEEDS  {message}"),
        // The walk never scores, so the chain's verdicts cannot reach here.
        _ => unreachable!("generate scores nothing"),
    }
}

/// What the walk is carrying when it reaches the emit.
///
/// Printed because "the stage ran" and "the stage's output survived to the writer" are different
/// claims, and the first does not imply the second.
fn carried(walk: &Walk) {
    let kinds: Vec<String> = walk.paths.iter().map(|(k, l)| format!("{k} {}", l.len())).collect();
    println!(
        "  carried: {} prefabs, paths [{}]",
        walk.prefabs.len(),
        if kinds.is_empty() { "none".to_string() } else { kinds.join(", ") }
    );
}

fn summarise(outcomes: &[Outcome]) {
    let ran = outcomes.iter().filter(|o| matches!(o, Outcome::Ran(_))).count();
    let unported = outcomes.iter().filter(|o| matches!(o, Outcome::Unported)).count();
    let idle = outcomes.iter().filter(|o| matches!(o, Outcome::Idle(_))).count();
    let failed = outcomes.len() - ran - unported - idle;
    println!(
        "\n  {ran} ran, {unported} not ported, {idle} idle (the game did nothing there either), \
         {failed} blocked on capture data"
    );
}

/// Write the `.map`, or say precisely why the bytes would be a lie.
fn emit(
    args: &Args, inputs: &pipeline::Inputs, generated: Generated, opts: &pipeline::Options,
    settings: &Settings, progress: Progress,
) -> usize {
    let Some(out) = &args.out else {
        // With nothing to write, a blocked stage is the only failure there is to report.
        let blocked = generated.outcomes.iter().filter(|o| matches!(o, Outcome::Failed(_))).count();
        progress.done(None);
        return if args.partial { 0 } else { blocked };
    };
    let assembling = std::time::Instant::now();
    let (mut map, gaps) = match generated.into_map(opts) {
        Ok(emitted) => emitted,
        Err(gaps) => {
            worldgen::say_err!("\n  emit: refusing to write {}", out.display());
            for reason in &gaps {
                worldgen::say_err!("    {reason}");
            }
            worldgen::say_err!("    pass --partial to write it anyway, knowing the above");
            progress.error(&format!("refusing to write {}: {}", out.display(), gaps.join("; ")));
            return 1;
        }
    };
    let applied = match post(args, inputs, &settings.post, &mut map.world) {
        Ok(applied) => applied,
        Err(e) => {
            worldgen::say_err!("\n  post: {e}");
            progress.error(&format!("post: {e}"));
            return 1;
        }
    };
    let assemble = assembling.elapsed();
    let encoding = std::time::Instant::now();
    let bytes = worldgen::formats::mapfile::write(&map, worldgen::runtime::par::Par::new(args.threads));
    let encode = encoding.elapsed();
    let storing = std::time::Instant::now();
    let stored = std::fs::write(out, &bytes)
        .map_err(|e| format!("{}: {e}", out.display()))
        .and_then(|()| settings.write_beside(out, &applied));
    if args.profile {
        println!(
            "\n  emit time: assemble {:.2}s, encode {:.2}s, write {:.2}s",
            assemble.as_secs_f64(), encode.as_secs_f64(), storing.elapsed().as_secs_f64(),
        );
    }
    match stored {
        Ok(beside) => {
            println!("\n  emit: {} — {} bytes, {} prefabs, {} paths",
                out.display(), bytes.len(), map.world.prefabs.len(), map.world.paths.len());
            println!("  settings: {}", beside.display());
            for reason in &gaps {
                println!("    INCOMPLETE: {reason}");
            }
            progress.done(Some(out));
            0
        }
        Err(error) => {
            worldgen::say_err!("\n  emit: {error}");
            progress.error(&error);
            1
        }
    }
}
