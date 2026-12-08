//! Seed search: a filter over the statistics a walk can measure, checked at the first boundary
//! where each term is decidable so a candidate is dropped as early as its first miss.
//!
//! [`run_one`] is one candidate in this process. Candidates must not run concurrently in one
//! process: `RustNative`'s `generate_height` leaves seed-dependent state that the other three base
//! generators read (`worldgen-lab reuse`), so concurrency is process-level — see `worldgen search`.

pub mod catalog;
pub mod filter;
pub mod judge;
pub mod measure;
pub mod plan;

use crate::formats::json::Value;
use crate::formats::mapfile;
use crate::pipeline::{self, Inputs, Options};

pub use filter::Filter;
pub use judge::{Judge, Rejected};

/// One candidate's result.
pub struct Candidate {
    pub seed: u32,
    pub rejected: Option<Rejected>,
    /// The terms' last measured values, in filter order.
    pub values: Vec<(String, Option<f64>)>,
    pub early: Value,
    /// Set for a hit: the final world's profile — see [`judge::profile`].
    pub profile: Option<Value>,
    pub gaps: Vec<String>,
    /// Set for a hit when `emit` was asked for and the map could be assembled.
    pub map: Option<mapfile::Map>,
}

/// Walk `seed` under `filter`, stopping at the first decisive miss. `emit` assembles a hit's map,
/// gaps or not when `opts.partial` is set.
pub fn run_one(seed: u32, size: u32, filter: &Filter, inputs: &Inputs, opts: &Options, emit: bool)
    -> Result<Candidate, String>
{
    // Only a directory this candidate created is removed: `generate` for the same (seed, size)
    // in another process shares the path.
    let created = !pipeline::genesis::work_path(seed, size, inputs.rules.trace.as_deref()).exists();
    let prepared = pipeline::prepare(seed, size, inputs)?;
    let work = prepared.work.clone();
    let mut judge = Judge::new(filter, &prepared.records);
    let generated = prepared.run(inputs, opts, &mut judge);
    if created {
        let _ = std::fs::remove_dir_all(&work);
    }
    let hit = judge.hit();
    let profile = hit.then(|| judge::profile(&generated.walk, filter));
    let values = filter.terms.iter().map(|t| t.label.clone()).zip(judge.values.iter().copied()).collect();
    let early = Value::Object(std::mem::take(&mut judge.early).into_iter().collect());
    let map = if hit && emit { generated.into_map(opts).ok().map(|(map, _)| map) } else { None };
    Ok(Candidate { seed, rejected: judge.rejected, values, early, profile, gaps: judge.gaps, map })
}
