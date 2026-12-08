//! `worldgen search-worker` — one search process: seeds on stdin, one result line per seed on
//! stdout, prefixed [`RESULT`] because stages print to stdout too. Spawned by `search`, never by
//! hand. Seeds run one at a time: see `worldgen::search` on why not concurrently.

use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::time::Instant;

use worldgen::formats::json::{object, Value};
use worldgen::pipeline;
use worldgen::search::{self, Candidate};

use super::super::args::Args;
use super::super::entry::fail;
use super::super::env::FromEnv;

pub const RESULT: &str = "@@search ";

pub fn run(args: &Args) -> usize {
    let filter_path = args.search.filter.as_ref().unwrap_or_else(|| fail("search-worker needs --filter"));
    let filter = search::filter::read(filter_path, args.size).unwrap_or_else(|e| fail(&e));
    let inputs = pipeline::Inputs::from_env(args);
    let opts = pipeline::Options {
        position_y: args.position_y,
        threads: args.threads,
        profile: worldgen::runtime::profile::Profile::shared(false),
        partial: true,
        timestamp: args.timestamp.unwrap_or(0),
        switches: pipeline::Switches::from_env(args),
        debug: pipeline::Debug::from_env(args),
    };
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    for line in stdin.lock().lines() {
        let Ok(seed) = line.unwrap_or_default().trim().parse::<u32>() else { break };
        let started = Instant::now();
        let emit = args.search.maps.is_some();
        let line = match search::run_one(seed, args.size, &filter, &inputs, &opts, emit) {
            Ok(candidate) => {
                let map = write_map(args, &candidate);
                result(args.size, &candidate, map, started.elapsed().as_secs_f64())
            }
            Err(message) => object([
                ("seed", Value::Number(seed as f64)),
                ("error", Value::String(message)),
            ]),
        };
        let _ = writeln!(stdout, "{RESULT}{}", line.to_json());
        let _ = stdout.flush();
    }
    0
}

fn write_map(args: &Args, candidate: &Candidate) -> Option<PathBuf> {
    let (dir, map) = (args.search.maps.as_ref()?, candidate.map.as_ref()?);
    let path = dir.join(format!("{}-{}.map", args.size, candidate.seed));
    let bytes = worldgen::formats::mapfile::write(map, worldgen::runtime::par::Par::new(args.threads));
    std::fs::create_dir_all(dir).and_then(|()| std::fs::write(&path, bytes)).ok()?;
    Some(path)
}

fn number(value: Option<f64>) -> Value {
    value.map_or(Value::Null, Value::Number)
}

fn result(size: u32, c: &Candidate, map: Option<PathBuf>, seconds: f64) -> Value {
    let rejected = c.rejected.as_ref().map_or(Value::Null, |r| object([
        ("term", Value::String(r.term.clone())),
        ("at", Value::Number(r.at as f64)),
        ("after", Value::String(r.after.clone())),
        ("value", Value::Number(r.value)),
    ]));
    object([
        ("seed", Value::Number(c.seed as f64)),
        ("size", Value::Number(size as f64)),
        ("hit", Value::Bool(c.profile.is_some())),
        ("rejected", rejected),
        ("values", object(c.values.iter().map(|(k, v)| (k.clone(), number(*v))))),
        ("early", c.early.clone()),
        ("profile", c.profile.clone().unwrap_or(Value::Null)),
        ("gaps", Value::Array(c.gaps.iter().cloned().map(Value::String).collect())),
        ("map", map.map_or(Value::Null, |p| Value::String(p.display().to_string()))),
        ("seconds", Value::Number(seconds)),
    ])
}
