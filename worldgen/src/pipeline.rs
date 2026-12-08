//! `(seed, size) -> .map`: world genesis, the stage walk over the registry, and emission.
//!
//! [`generate`] is the trace-free run. `chain` drives the same [`Walk`] from captured boundaries
//! with its own [`Driver`]; the scoring lives with it in the CLI, the walk and the emission here.
//! Everything else a run reads is an explicit value — [`Inputs`], and `Options::{switches, debug}`.

pub mod boundary;
pub mod emit;
pub(crate) mod genesis;
mod prefetch;
pub mod schedule;
pub(crate) mod walk;

use std::path::PathBuf;

use crate::formats::mapfile;
use crate::runtime::profile;
use crate::terrain::Terrain;

pub use crate::runtime::inputs::{Bakes, Debug, Inputs, Rules, Switches};
pub use boundary::{Boundary, Flow};
pub use schedule::Record;
pub use walk::{Driver, Failure, Quiet, Setup, Source, Walk};

/// Configure the two process-wide sinks from `debug`: the deflate cache and the modifier height
/// trace are reached from readers and helpers no stage context passes through. Call once, before
/// any stage runs.
pub fn install_process_sinks(debug: &Debug) {
    crate::runtime::report::install(Some(crate::runtime::report::console));
    crate::formats::json::set_disk_cache(!debug.no_deflate_cache);
    crate::prefab::terrainmodifier::trace::set_enabled(debug.height_trace);
}

/// What one scheduled stage did.
///
/// The walk itself produces `Ran`, `Unported` and `Failed`; a driver refines them against whatever
/// oracle it has. Deliberately not `Result`: "no implementation" and "the implementation could not
/// run" are different backlog items and must not merge into one count.
pub enum Outcome {
    /// What the stage actually produced — path lists by kind and prefabs added.
    ///
    /// Carried rather than discarded because "the stage ran" and "the stage produced something" are
    /// different claims, and reporting only the first lets a no-op stage read as `ok`.
    Ran(String),
    Unported,
    Failed(String),
    /// The stage refused, and the capture's own boundary pair proves the game changed nothing at
    /// that order either — so the refusal cannot make the emitted map wrong.
    ///
    /// **An oracle, not a guess**: the game's `-in` and `-out` snapshots for the order are compared
    /// byte for byte, and a refusal is only reclassified when they agree.
    Idle(String),
    /// Ran, and matched the capture's `-out`.
    Chained,
    /// Matched, but every layer it claimed was already byte-identical at the `-in` boundary. The
    /// comparison cannot tell a correct port from one that returns its input, so this is not a pass.
    Identity,
    /// Ran, but nothing to compare it against. Counted apart from `Chained` so a missing capture
    /// cannot read as a pass.
    Unscored,
    Drifted(String),
    /// The stage's own claims matched, but a layer it did NOT claim disagrees with the snapshot.
    ///
    /// Nothing else looks at a layer between the stage that last wrote it and the stage that next
    /// claims it, so a wrong one rides silently to the end.
    Stale(String),
    /// Not a failure: the honest record that this order's state came from the capture and not from
    /// the port.
    Patched,
}

pub struct Options {
    pub position_y: f32,
    /// Worker count for `par`; 0 is one per core.
    pub threads: usize,
    pub profile: profile::Shared,
    /// Emit the `.map` even though some stage did not run. Off by default, and that default is the
    /// point — a map missing a placer's output is a valid container holding a world the game would
    /// not produce.
    pub partial: bool,
    /// The `.map`'s `timestamp_ms` — see [`emit::map`].
    pub timestamp: i64,
    pub switches: Switches,
    pub debug: Debug,
}

/// A trace-free run, ready to walk.
pub struct Prepared {
    pub(crate) seed: u32,
    pub(crate) size: u32,
    /// `Inputs::schedule`: a trace whose `stages.jsonl` is the stage sequence for this size. Only
    /// the class, `Description`, seed offset and scene fields are used — all four static per
    /// `(build, size)`, WORKER-PLAN §2a. Orders are a running record counter that moves with the
    /// world, so they are never carried from one seed to another.
    pub schedule: PathBuf,
    pub records: Vec<Record>,
    /// See [`genesis::work_dir`].
    pub work: PathBuf,
    base: u32,
}

pub struct Generated {
    pub(crate) size: u32,
    pub walk: Walk,
    pub outcomes: Vec<Outcome>,
}

/// Read the schedule and synthesise the work directory.
pub fn prepare(seed: u32, size: u32, inputs: &Inputs) -> Result<Prepared, String> {
    let schedule = inputs.schedule.clone().ok_or(
        "generate needs --schedule TRACE — the stage sequence for this size. See WORKER-PLAN §2a",
    )?;
    let mut records = schedule::stage_records(&schedule)?;
    override_stages(&inputs.overrides, &mut records)?;
    // The first record's seed IS the world seed — `seedIn` at index 0 is `worldSeed + 0` — so the
    // offsets come out of the schedule without needing its `world.json`.
    let base = records.first().map(|record| record.seed).ok_or("the schedule has no stage records")?;
    let work = genesis::work_dir(seed, size, &schedule, inputs.rules.trace.as_deref())?;
    Ok(Prepared { seed, size, schedule, records, work, base })
}

/// The schedule's fields as the probe's `StagePrefix` leaves them. A rule matching no stage is an
/// error: in the game it is silent, and only the capture audit would catch it.
fn override_stages(overrides: &crate::runtime::overrides::Overrides, records: &mut [Record]) -> Result<(), String> {
    let mut hit = vec![false; overrides.stages.len()];
    for record in records.iter_mut() {
        for i in overrides.apply_stage(&record.class, &mut record.fields)? {
            hit[i] = true;
        }
    }
    match hit.iter().position(|h| !h) {
        Some(i) => Err(format!("overrides: stages[{i}] ({}) matches no stage in the schedule", overrides.stages[i].kind)),
        None => Ok(()),
    }
}

impl Prepared {
    /// Every stage from genesis, reported through `driver`.
    pub fn run(self, inputs: &Inputs, opts: &Options, driver: &mut impl Driver) -> Generated {
        let terrain = Terrain::new(self.size, opts.position_y);
        let mut walk = Walk::new(genesis::world(self.size, opts.position_y));
        let asset_rules = prefetch::start_asset_rules(&self.work, &inputs.rules);
        let setup = Setup {
            terrain: &terrain,
            world_seed: self.seed,
            par: crate::runtime::par::Par::new(opts.threads),
            profile: &opts.profile,
            inputs,
            switches: &opts.switches,
            debug: &opts.debug,
            source: Source::Generated { work: self.work, base: self.base },
        };
        let outcomes = walk.run(&self.records, &setup, driver);
        asset_rules.join_and_record(&opts.profile);
        Generated { size: self.size, walk, outcomes }
    }
}

#[allow(dead_code)] // the one-call library entry point for non-CLI consumers; see lib.rs
pub(crate) fn generate(seed: u32, size: u32, inputs: &Inputs, opts: &Options) -> Result<Generated, String> {
    Ok(prepare(seed, size, inputs)?.run(inputs, opts, &mut Quiet))
}

impl Generated {
    /// See [`emit::gaps`].
    pub(crate) fn gaps(&self) -> Vec<String> {
        emit::gaps(&self.walk, &self.outcomes)
    }

    /// The `.map` and the gaps it was written despite, or the gaps alone when they block it and
    /// `opts.partial` is off.
    pub fn into_map(self, opts: &Options) -> Result<(mapfile::Map, Vec<String>), Vec<String>> {
        let gaps = self.gaps();
        if !gaps.is_empty() && !opts.partial {
            return Err(gaps);
        }
        Ok((emit::map(self.walk, self.size, opts.timestamp), gaps))
    }
}
