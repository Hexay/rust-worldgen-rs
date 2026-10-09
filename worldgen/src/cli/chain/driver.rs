//! The chain's [`Driver`]: per-stage scoring, patching from the capture, and the report row.

use std::path::PathBuf;

use worldgen::pipeline::schedule::captured_spawns_before;
use worldgen::pipeline::{Driver, Failure, Outcome, Record, Walk};
use worldgen::stagekit::StageOut;
use worldgen::formats::snapshots::snapshot_dir;

use super::profile::{self, Chart, Mark};
use super::score::{self, Compared};
use crate::cli::args::Args;

#[derive(Default)]
pub struct Tally {
    pub chained: usize,
    pub identity: usize,
    pub unscored: usize,
    pub patched: usize,
    pub failures: usize,
    pub first_drift: Option<(u32, String, String)>,
}

/// What one row measured. Reset as each record is admitted.
#[derive(Default)]
struct Row {
    truth: Option<PathBuf>,
    input_dir: Option<PathBuf>,
    ran: f64,
    scored: f64,
    churn: (usize, usize),
    held: (usize, usize),
    io: u64,
    span: Option<Mark>,
    compared: Option<Compared>,
}

pub struct Chain<'a> {
    pub args: &'a Args,
    pub trace: PathBuf,
    pub snapshots: PathBuf,
    /// Every logical record, `--from` or not — the spawn counts behind [`Self::patch`].
    pub schedule: &'a [Record],
    pub chart: Chart,
    pub tally: Tally,
    row: Row,
}

impl<'a> Chain<'a> {
    pub fn new(args: &'a Args, trace: PathBuf, schedule: &'a [Record]) -> Self {
        Chain {
            args,
            snapshots: trace.join("snapshots"),
            trace,
            schedule,
            chart: Chart::new(args.profile),
            tally: Tally::default(),
            row: Row::default(),
        }
    }

    /// Re-seeds the layers from this order's `-out` and the spawns from `prefabs.json` through this
    /// order, so `ProcessProceduralObjects` downstream does not read a list short of this stage's.
    fn patch(&self, record: &Record, walk: &mut Walk) -> Outcome {
        if let Ok(spawns) = captured_spawns_before(&self.trace, self.schedule, record.order + 1) {
            walk.prefabs = spawns;
        }
        score::patch(&mut walk.state, self.args.size, self.args.position_y, self.row.truth.as_deref())
    }

    fn span_seconds(&self) -> f64 {
        self.row.span.as_ref().map_or(0.0, Mark::seconds)
    }

    /// `ProcessProceduralObjects` with no spawn or mesh chunk before it refuses; that is right only
    /// when the capture moved none of the layers it writes either.
    fn nothing_registered(&self, record: &Record, walk: &Walk) -> bool {
        let (Some(input), Some(truth)) = (&self.row.input_dir, &self.row.truth) else { return false };
        record.class == worldgen::stages::registry::PROCEDURAL_OBJECTS
            && walk.prefabs.is_empty()
            && walk.procedural.is_empty()
            && ["height", "water", "topology", "alpha"].into_iter().all(|name| {
                let read = |dir: &std::path::Path| std::fs::read(dir.join(format!("{name}.bin"))).ok();
                read(input).is_some_and(|bytes| Some(bytes) == read(truth))
            })
    }
}

impl Driver for Chain<'_> {
    fn admit(&mut self, record: &Record) -> bool {
        if self.args.order.is_some_and(|last| record.order > last) {
            return false;
        }
        let name = format!("{:03}-{}", record.order, record.class);
        self.row = Row {
            truth: snapshot_dir(&self.snapshots, &name),
            input_dir: snapshot_dir(&self.snapshots, &format!("{name}-in")),
            ..Row::default()
        };
        true
    }

    fn unported(&mut self, record: &Record, walk: &mut Walk) -> Outcome {
        if self.args.no_patch {
            return Outcome::Patched;
        }
        let span = profile::mark();
        let outcome = self.patch(record, walk);
        self.row.scored = span.seconds();
        outcome
    }

    fn begin(&mut self, _record: &Record) {
        self.row.span = Some(profile::mark());
    }

    fn returned(&mut self, _record: &Record) {
        if let Some(span) = self.row.span.take() {
            self.row.ran = span.seconds();
            self.row.churn = span.churn();
            self.row.held = span.held();
        }
        self.row.span = Some(profile::mark());
    }

    fn failed(&mut self, record: &Record, failure: Failure, walk: &mut Walk) -> Outcome {
        let outcome = match failure {
            Failure::Refused(_) if self.nothing_registered(record, walk) => Outcome::Identity,
            Failure::Refused(message) => Outcome::Failed(message),
            Failure::Empty => {
                self.row.scored = self.span_seconds();
                Outcome::Failed("the port wrote no layer — nothing to score".into())
            }
        };
        // Recover the state from the capture so the REST of the walk is still testing something.
        // Left stale, a failed stage silently poisons every stage after it, and its drift is blamed
        // on a downstream stage.
        if !self.args.no_patch {
            self.patch(record, walk);
        }
        outcome
    }

    fn inspect(&mut self, _record: &Record, out: &StageOut) {
        // `--no-score` withholds the boundary from the scorer and **not** from `patch`: patching is
        // how the walk continues past a stage the port has no implementation for, so a run without
        // it generates a different world. What goes away is the comparison, which is GBs of
        // reads per map at 4500 and work no production run would do.
        if self.args.no_score {
            return;
        }
        if let Some(truth) = &self.row.truth {
            self.row.compared = Some(score::compare(out, truth, self.row.input_dir.as_deref()));
        }
    }

    fn judge(&mut self, _record: &Record, _claim: String, walk: &Walk) -> Outcome {
        let outcome = match (self.row.compared.take(), &self.row.truth) {
            (Some(found), Some(truth)) => {
                self.row.io = found.io;
                score::verdict(found, &walk.state, truth)
            }
            _ => Outcome::Unscored,
        };
        self.row.scored = self.span_seconds();
        outcome
    }

    /// `terrain` is a seventh World layer that no snapshot carries, so a patched or failed
    /// `GenerateTerrainMesh` still hands the emit the height map as the walk holds it at that order.
    fn holds_order(&self, _outcome: &Outcome) -> bool {
        true
    }

    fn end(&mut self, record: &Record, outcome: &Outcome, _walk: &Walk, _took: std::time::Duration) {
        let tally = &mut self.tally;
        match outcome {
            Outcome::Chained => tally.chained += 1,
            Outcome::Identity => tally.identity += 1,
            Outcome::Unscored => tally.unscored += 1,
            Outcome::Patched => tally.patched += 1,
            Outcome::Stale(what) => {
                tally.failures += 1;
                if tally.first_drift.is_none() {
                    tally.first_drift = Some((record.order, record.class.clone(), format!("stale {what}")));
                }
            }
            Outcome::Drifted(what) => {
                tally.failures += 1;
                if tally.first_drift.is_none() {
                    tally.first_drift = Some((record.order, record.class.clone(), what.clone()));
                }
            }
            _ => tally.failures += 1,
        }
        let row = &self.row;
        self.chart.push(profile::Row {
            order: record.order,
            class: record.class.clone(),
            outcome: label(outcome),
            run: row.ran,
            score: row.scored,
            churn: row.churn.0,
            calls: row.churn.1,
            io: row.io,
            game: record.game_ms,
            held: row.held,
        });
        report(record, outcome, self.args.report, self.args.profile.then_some((row.ran, row.scored)));
    }
}

fn label(outcome: &Outcome) -> &'static str {
    match outcome {
        Outcome::Chained => "chained",
        Outcome::Identity => "identity",
        Outcome::Unscored => "unscored",
        Outcome::Drifted(_) => "DRIFT",
        Outcome::Stale(_) => "STALE",
        Outcome::Patched => "patched",
        _ => "FAILED",
    }
}

fn report(record: &Record, outcome: &Outcome, verbose: usize, timing: Option<(f64, f64)>) {
    let line = match outcome {
        Outcome::Chained => "ok".to_string(),
        Outcome::Identity => "matched, but IDENTITY boundary — proves nothing".to_string(),
        Outcome::Unscored => "ran, UNSCORED (no -out snapshot)".to_string(),
        Outcome::Patched if verbose == 0 => return,
        Outcome::Patched => "patched (unported)".to_string(),
        Outcome::Drifted(what) => format!("DRIFT  {what}"),
        Outcome::Stale(what) => format!("STALE  claims ok, but the state carries: {what}"),
        Outcome::Failed(message) => format!("ERROR  {message}"),
        // The walk's own `Ran`/`Unported` never survive a chain driver's hooks.
        _ => unreachable!("the chain driver settles every row"),
    };
    let label = record.label();
    // The timing suffix is what makes a long walk watchable: without it the only signal that a stage
    // is expensive is the pause before its line appears, which is invisible in a captured log.
    match timing {
        Some((run, score)) => {
            let run = worldgen::runtime::profile::format_seconds(run);
            let score = worldgen::runtime::profile::format_seconds(score);
            println!("  {:>4}  {:44}  {:>9} {:>9}  {line}", record.order, label, run, score);
        }
        None => println!("  {:>4}  {:44}  {line}", record.order, label),
    }
}
