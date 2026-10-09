//! `worldgen-lab stage --order N --trace DIR` — run one ported stage against its captured boundary.
//!
//! The point of the whole-pipeline capture: a stage is scored against the state the game actually
//! had when it ran, so it can be ported without every stage before it also being ported.
//!
//! Exit code is the failure count, like every other command, so `verify.ps1` reads it unchanged.

use std::path::Path;
use std::time::Instant;

use worldgen::terrain::context::Context;
use worldgen::formats::json::Value;
use worldgen::stagekit::{StageOut, UNTESTABLE};
use worldgen::stages::registry::{self, StageImpl};

use super::args::Args;
use super::common::fail;

mod accumulate;
mod exec;
mod lookup;
mod score;

use exec::{execute, Accumulated, Env, Job};
use lookup::{boundary, number, stage_record, text};

pub fn run(args: &Args) -> usize {
    let trace = match &args.trace {
        Some(trace) => trace.clone(),
        None => fail("stage needs --trace"),
    };
    let order = match args.order {
        Some(order) => order,
        None => fail("stage needs --order"),
    };

    let record = match stage_record(&trace, order) {
        Ok(record) => record,
        Err(message) => fail(&message),
    };
    let class = record.get("type").and_then(text).unwrap_or_default();
    // stages.jsonl records the fully-qualified name; the registry keys on the bare class.
    let class = class.rsplit('.').next().unwrap_or(&class).to_string();
    let fields = record.get("fields").cloned().unwrap_or(Value::Null);
    let description = fields.get("Description").and_then(text);
    let seed = record.get("seedIn").and_then(number).unwrap_or(0.0) as u32;

    println!("stage {order}  {class}{}", description.as_deref().map(|d| format!("  \"{d}\"")).unwrap_or_default());

    let implementation = match registry::find(&class, description.as_deref()) {
        Some(implementation) => implementation,
        // Not a failure: an unported stage is untested, the same distinction verify.ps1 draws.
        None => {
            println!("  not ported");
            return 0;
        }
    };

    let snapshots = trace.join("snapshots");
    let (input_dir, truth_dir) = match boundary(&snapshots, order, &class) {
        Ok(pair) => pair,
        Err(message) => fail(&message),
    };

    let env = match Env::new(args, &trace) {
        Ok(env) => env,
        Err(message) => fail(&message),
    };
    let load_started = Instant::now();
    let input = match Context::load(args.size, args.position_y, &input_dir) {
        Ok(context) => context,
        Err(message) => fail(&message),
    };
    let load = load_started.elapsed().as_secs_f64();

    let accumulated = match accumulate_or_exit_code(&env, &trace, order, &class) {
        Ok(accumulated) => accumulated,
        Err(code) => return code,
    };
    if accumulate::needed(&class) && accumulated.spawns.is_empty() && accumulated.procedural.is_empty() {
        return accumulate::nothing_registered(&input_dir, &truth_dir, order);
    }

    let run_started = Instant::now();
    let job = Job { order, class: &class, seed, fields: &fields, input: &input, input_dir: &input_dir, trace: &trace };
    let produced = match execute_or_exit_code(&implementation, &env, &job, &accumulated) {
        Ok(produced) => produced,
        Err(code) => return code,
    };
    let ran = run_started.elapsed().as_secs_f64();

    print_timing(&record, &env, load, ran);

    // A stage that claims nothing cannot be scored. Some stages leave the maps byte-identical, so an empty return would otherwise pass while testing nothing.
    if produced.is_empty() {
        println!("  NO CLAIM  the port wrote no layer — nothing to score");
        return 1;
    }

    score::score_and_print_verdict(args, &env, &trace, &input_dir, &truth_dir, produced)
}

/// `Err` is the exit code, its line already printed.
fn accumulate_or_exit_code(env: &Env, trace: &Path, order: u32, class: &str) -> Result<Accumulated, usize> {
    if accumulate::needed(class) {
        match accumulate::before(env, trace, order) {
            Ok(accumulated) => Ok(accumulated),
            Err(message) if message.starts_with(UNTESTABLE) => {
                println!("  {message}");
                Err(0)
            }
            Err(message) => {
                println!("  ERROR  {message}");
                Err(1)
            }
        }
    } else {
        Ok(Accumulated::default())
    }
}

/// `Err` is the exit code, its line already printed.
fn execute_or_exit_code(
    implementation: &StageImpl,
    env: &Env,
    job: &Job,
    accumulated: &Accumulated,
) -> Result<StageOut, usize> {
    match execute(implementation, env, job, accumulated) {
        Ok(produced) => Ok(produced),
        // Untested, not wrong — see `UNTESTABLE`.
        Err(message) if message.starts_with(UNTESTABLE) => {
            println!("  {message}");
            Err(0)
        }
        Err(message) => {
            println!("  ERROR  {message}");
            // The error path needs the notes as much as the scoring path does: a stage that refuses
            // *because* the trace is short is the clearest case of "this capture cannot settle this".
            worldgen::runtime::degraded::report("         ");
            Err(1)
        }
    }
}

fn print_timing(record: &Value, env: &Env, load: f64, ran: f64) {
    // Load and run are reported apart on purpose: a regression in a stage's *inputs* and one in its
    // algorithm look the same in a single wall time.
    let traced = record.get("ms").and_then(number).unwrap_or(0.0) / 1000.0;
    println!(
        "  {:.3}s load   {:.3}s run   {:.3}s traced ({})",
        load,
        ran,
        traced,
        if ran > 0.0 && traced > 0.0 {
            format!("{:.1}x", traced / ran)
        } else {
            "-".to_string()
        }
    );
    if env.profile.enabled() {
        print!("{}", env.profile.table());
    }
}
