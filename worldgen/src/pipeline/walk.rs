//! The stage walk: every scheduled record, resolved in the registry, run on the state the previous
//! one left, and folded back into it. `generate` and `chain` both drive this one loop; what they do
//! around each stage — scoring, patching, reporting — is a [`Driver`].

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::formats::addprefab::Added;
use crate::terrain::context::Context;
use crate::runtime::inputs::{Debug, Inputs, Switches};
use crate::terrain::maps;
use crate::runtime::par::Par;
use crate::stagekit::path::PathList;
use crate::unity::physx::Placed;
use crate::runtime::profile;
use crate::stagekit::{self, Handoff, StageCtx, StageOut};
use crate::stages::registry;
use crate::stages::river;
use crate::terrain::Terrain;
use crate::formats::snapshots::snapshot_dir;

use super::boundary::{Boundary, Flow};
use super::schedule::Record;
use super::Outcome;

/// What the walk carries from stage to stage.
pub struct Walk {
    pub state: Context,
    /// `Serialization.AddPrefab` order across the whole run, which is stage order and then call
    /// order within a stage — exactly the order the walk visits.
    pub prefabs: Vec<Added>,
    /// One entry per path kind. A stage claims every path of its kind, not only the ones it added,
    /// so the last claim of a kind is that kind's final state — see `StageOut::paths`.
    pub paths: Vec<(&'static str, Vec<PathList>)>,
    /// Keyed by path name and replaced rather than appended, so a stage that rebuilds a route
    /// supersedes the earlier chain for that name instead of leaving two.
    pub(crate) procgen: Vec<(String, Vec<[i32; 2]>)>,
    /// Appended, never replaced: each mesh stage contributes its own chunks — see
    /// `StageOut::procedural`.
    pub procedural: Vec<Placed>,
    /// `World.AddMap("terrain", TerrainMeta.HeightMap.ToByteArray())` — the height map as it stood at
    /// `GenerateTerrainMesh`'s order, not a mesh. Later stages keep editing height, so it is taken as
    /// the walk passes that order rather than reconstructed at the end.
    pub terrain_layer: Option<Vec<u8>>,
    pub(crate) handoff: Handoff,
}

/// Where each stage's side inputs — path dumps, landmarks, `world.json` — come from.
pub enum Source {
    /// A synthesised work directory (see [`super::genesis::work_dir`]). The schedule's seeds belong
    /// to the world it was captured at; only their offset from `base` transfers.
    Generated { work: PathBuf, base: u32 },
    /// Each stage's own captured `-in` boundary — NOT `-out`: a layout stage reads its side inputs
    /// from this directory, and handing it the stage's own output makes it read the paths it was
    /// supposed to produce.
    Captured { trace: PathBuf },
}

impl Source {
    /// `(seed, input_dir, trace)` for one record.
    fn wiring(&self, record: &Record, world_seed: u32) -> (u32, PathBuf, &Path) {
        match self {
            Source::Generated { work, base } => {
                (world_seed.wrapping_add(record.seed.wrapping_sub(*base)), work.clone(), work)
            }
            Source::Captured { trace } => {
                let snapshots = trace.join("snapshots");
                let name = format!("{:03}-{}-in", record.order, record.class);
                let input = snapshot_dir(&snapshots, &name).unwrap_or(snapshots);
                (record.seed, input, trace)
            }
        }
    }

    /// Whether stages see what earlier stages in this run produced. A captured walk reads its paths
    /// from the boundary, which is what every scored row was scored against; threading the
    /// accumulators there would change those rows.
    fn threads_accumulators(&self) -> bool {
        matches!(self, Source::Generated { .. })
    }

    /// Whether `class` sees this run's spawns and mesh chunks. `ProcessProceduralObjects` has no
    /// boundary to read them from, so a captured walk threads them to it alone.
    fn threads_spawns(&self, class: &str) -> bool {
        self.threads_accumulators() || class == registry::PROCEDURAL_OBJECTS
    }
}

/// What every stage in one walk shares.
pub struct Setup<'a> {
    pub terrain: &'a Terrain,
    pub world_seed: u32,
    pub par: Par,
    pub profile: &'a profile::Shared,
    pub inputs: &'a Inputs,
    pub switches: &'a Switches,
    pub debug: &'a Debug,
    pub source: Source,
}

/// Why a stage that has an implementation produced nothing. The state is untouched either way.
pub enum Failure {
    Refused(String),
    /// Returned `Ok` with nothing claimed — see `StageOut::is_empty`.
    Empty,
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Failure::Refused(message) => f.write_str(message),
            Failure::Empty => f.write_str("the port wrote no layer"),
        }
    }
}

/// The hooks a walk calls around each stage, in order: `boundary`, `admit`, then either `unported`,
/// or `begin` / `returned` and then `failed` or `inspect` / `judge`; then `end`. A walk that runs
/// every record calls `boundary` once more after the last.
pub trait Driver {
    fn boundary(&mut self, _at: &Boundary) -> Flow {
        Flow::Continue
    }
    /// Called first for every record; `false` ends the walk before it.
    fn admit(&mut self, _record: &Record) -> bool {
        true
    }
    /// The registry has no implementation for this record.
    fn unported(&mut self, _record: &Record, _walk: &mut Walk) -> Outcome {
        Outcome::Unported
    }
    /// Immediately before the stage runs.
    fn begin(&mut self, _record: &Record) {}
    /// Immediately after the stage returns, before anything is folded.
    fn returned(&mut self, _record: &Record) {}
    fn failed(&mut self, _record: &Record, failure: Failure, _walk: &mut Walk) -> Outcome {
        Outcome::Failed(failure.to_string())
    }
    /// The claim, before it is folded into the state — once applied, a wrong layer is
    /// indistinguishable from a right one.
    fn inspect(&mut self, _record: &Record, _out: &StageOut) {}
    /// After the fold. `claim` names what the stage produced: path lists by kind and prefabs added.
    fn judge(&mut self, _record: &Record, claim: String, _walk: &Walk) -> Outcome {
        Outcome::Ran(claim)
    }
    /// Whether the state after `outcome` is the world at this order — gates the terrain layer.
    fn holds_order(&self, outcome: &Outcome) -> bool {
        matches!(outcome, Outcome::Ran(_))
    }
    /// The row is settled. `took` is the stage's own time: lookup, run and fold, no `failed` or
    /// `unported` hook.
    fn end(&mut self, _record: &Record, _outcome: &Outcome, _walk: &Walk, _took: Duration) {}
}

/// A driver that only walks.
pub struct Quiet;
impl Driver for Quiet {}

enum Stepped {
    Unported,
    Failed(Failure),
    Folded(Outcome),
}

impl Walk {
    pub fn new(state: Context) -> Walk {
        Walk {
            state,
            prefabs: Vec::new(),
            paths: Vec::new(),
            procgen: Vec::new(),
            procedural: Vec::new(),
            terrain_layer: None,
            handoff: Handoff::default(),
        }
    }

    /// Every record in order, until the driver stops admitting them.
    pub fn run(&mut self, records: &[Record], setup: &Setup, driver: &mut impl Driver) -> Vec<Outcome> {
        let mut outcomes = Vec::with_capacity(records.len());
        for (index, record) in records.iter().enumerate() {
            if driver.boundary(&Boundary { index, records, walk: self }) == Flow::Abort
                || !driver.admit(record)
            {
                return outcomes;
            }
            let at = Instant::now();
            let stepped = self.step(record, setup, driver);
            let took = at.elapsed();
            let outcome = match stepped {
                Stepped::Unported => driver.unported(record, self),
                Stepped::Failed(failure) => driver.failed(record, failure, self),
                Stepped::Folded(outcome) => outcome,
            };
            if record.class == "GenerateTerrainMesh" && driver.holds_order(&outcome) {
                self.terrain_layer = Some(maps::to_bytes_i16(&self.state.height));
            }
            driver.end(record, &outcome, self, took);
            outcomes.push(outcome);
        }
        // Nothing follows it, so its Flow has nothing to stop.
        let _ = driver.boundary(&Boundary { index: records.len(), records, walk: self });
        outcomes
    }

    fn step(&mut self, record: &Record, setup: &Setup, driver: &mut impl Driver) -> Stepped {
        let Some(stage) = registry::find(&record.class, record.description.as_deref()) else {
            return Stepped::Unported;
        };
        let (seed, input_dir, trace) = setup.source.wiring(record, setup.world_seed);
        let threaded = setup.source.threads_accumulators();
        let spawns = setup.source.threads_spawns(&record.class);
        driver.begin(record);
        let ctx = StageCtx {
            terrain: setup.terrain,
            seed,
            world_seed: setup.world_seed,
            // The emit substitutes the `.map`'s prefab section from these, so a walk always pays.
            claims: true,
            order: record.order,
            class: &record.class,
            input: &self.state,
            fields: &record.fields,
            input_dir: &input_dir,
            trace,
            par: setup.par,
            profile: setup.profile,
            dll: &setup.inputs.dll,
            inputs: setup.inputs,
            switches: setup.switches,
            debug: setup.debug,
            paths: if threaded { &self.paths[..] } else { &[] },
            spawns: if spawns { &self.prefabs[..] } else { &[] },
            procgen: if threaded { &self.procgen[..] } else { &[] },
            procedural: if spawns { &self.procedural[..] } else { &[] },
            // Not gated on `threaded`: its consumers already prefer the capture when one exists.
            handoff: &self.handoff,
        };
        let rivers = (record.class == registry::RIVER_MESHES).then(|| river::meshes::seen(&ctx).ok()).flatten();
        let produced = (stage.run)(&ctx);
        if rivers.is_some() {
            self.handoff.rivers = rivers;
        }
        driver.returned(record);
        let out = match produced {
            Err(message) => return Stepped::Failed(Failure::Refused(message)),
            Ok(out) if out.is_empty() => return Stepped::Failed(Failure::Empty),
            Ok(out) => out,
        };
        driver.inspect(record, &out);
        let claim = self.fold(out, threaded);
        Stepped::Folded(driver.judge(record, claim, self))
    }

    /// Accumulate what the stage produced, apply its layers, and summarise the claim.
    fn fold(&mut self, mut out: StageOut, threaded: bool) -> String {
        let mut claim: Vec<String> =
            out.paths.iter().map(|(kind, lists)| format!("{kind} {}", lists.len())).collect();
        if !out.added.is_empty() {
            claim.push(format!("{} prefabs", out.added.len()));
        }
        let spawns_before = self.prefabs.len();
        self.prefabs.append(&mut out.added);
        for chunk in &mut out.procedural {
            chunk.spawns_before = spawns_before;
        }
        self.procedural.append(&mut out.procedural);
        if let Some(delta) = out.erosion_delta.take() {
            self.handoff.erosion_delta = Some(delta);
        }
        if threaded {
            for (name, nodes) in std::mem::take(&mut out.procgen) {
                match self.procgen.iter_mut().find(|(path, _)| *path == name) {
                    Some((_, existing)) => *existing = nodes,
                    None => self.procgen.push((name, nodes)),
                }
            }
        }
        for (kind, lists) in std::mem::take(&mut out.paths) {
            match self.paths.iter_mut().find(|(name, _)| *name == kind) {
                Some((_, existing)) => *existing = lists,
                None => self.paths.push((kind, lists)),
            }
        }
        stagekit::apply(out, &mut self.state);
        claim.join(", ")
    }
}
