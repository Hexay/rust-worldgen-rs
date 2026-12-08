//! The search driver: evaluates the planned checks at each boundary and aborts the walk on the
//! first decisive miss.

use std::collections::BTreeMap;

use crate::formats::json::{object, Value};
use crate::pipeline::{Boundary, Driver, Failure, Flow, Outcome, Record, Walk};

use super::catalog;
use super::filter::{Filter, Kind};
use super::measure::{self, Placed};
use super::plan::{plan, Check, Mode};

/// Why a seed was dropped.
pub struct Rejected {
    pub term: String,
    /// The boundary: this many stages had run.
    pub at: usize,
    /// The last stage that ran — the one whose output decided it.
    pub after: String,
    pub value: f64,
}

pub struct Judge<'a> {
    filter: &'a Filter,
    checks: Vec<Check>,
    next: usize,
    resolved: Vec<bool>,
    pub rejected: Option<Rejected>,
    /// The latest value each term was measured at.
    pub values: Vec<Option<f64>>,
    /// Land and biome shares as their generators left them — the provisional values.
    pub early: BTreeMap<String, Value>,
    /// Stages that did not run, so their effect is missing from every later measurement.
    pub gaps: Vec<String>,
    pub completed: bool,
}

impl<'a> Judge<'a> {
    pub fn new(filter: &'a Filter, records: &[Record]) -> Judge<'a> {
        Judge {
            filter,
            checks: plan(filter, records),
            next: 0,
            resolved: vec![false; filter.terms.len()],
            rejected: None,
            values: vec![None; filter.terms.len()],
            early: BTreeMap::new(),
            gaps: Vec::new(),
            completed: false,
        }
    }

    pub fn hit(&self) -> bool {
        self.completed && self.rejected.is_none()
    }

    fn record_early(&mut self, at: &Boundary) {
        let state = &at.walk.state;
        match at.last().map(|r| r.class.as_str()) {
            Some("GenerateHeight") => {
                self.early.insert("landPercentageOfMap".into(), Value::Number(measure::land_percent(state)));
            }
            Some("GenerateBiome") => {
                self.early.insert("biomes".into(), biome_object(&measure::biome_percent(state)));
            }
            _ => {}
        }
    }
}

impl Driver for Judge<'_> {
    fn boundary(&mut self, at: &Boundary) -> Flow {
        self.record_early(at);
        self.completed = at.next().is_none();
        let mut placed: Option<Vec<Placed>> = None;
        while let Some(&check) = self.checks.get(self.next).filter(|c| c.at <= at.index) {
            self.next += 1;
            if self.resolved[check.term] || self.rejected.is_some() {
                continue;
            }
            let placed = placed.get_or_insert_with(|| measure::placed(at.walk));
            let term = &self.filter.terms[check.term];
            let (value, pass) = evaluate(&term.kind, check.mode, at.walk, placed, self.filter);
            self.values[check.term] = Some(value);
            match (check.mode, pass) {
                (Mode::Final, true) => self.resolved[check.term] = true,
                (_, true) => {}
                (_, false) => {
                    self.rejected = Some(Rejected {
                        term: term.label.clone(),
                        at: at.index,
                        after: at.last().map_or("start".to_string(), Record::label),
                        value,
                    });
                }
            }
        }
        if self.rejected.is_some() { Flow::Abort } else { Flow::Continue }
    }

    fn unported(&mut self, record: &Record, _walk: &mut Walk) -> Outcome {
        self.gaps.push(format!("{}: not ported", record.label()));
        Outcome::Unported
    }

    fn failed(&mut self, record: &Record, failure: Failure, _walk: &mut Walk) -> Outcome {
        self.gaps.push(format!("{}: {failure}", record.label()));
        Outcome::Failed(failure.to_string())
    }
}

fn matching<'p>(placed: &'p [Placed], fragment: &'p str) -> impl Iterator<Item = &'p Placed> {
    placed.iter().filter(move |p| p.path.as_deref().is_some_and(|path| path.contains(fragment)))
}

/// `(value, pass)` for one term under `mode`.
fn evaluate(kind: &Kind, mode: Mode, walk: &Walk, placed: &[Placed], filter: &Filter) -> (f64, bool) {
    let ranged = |value: f64, range: &super::filter::Range| match mode {
        Mode::Bound(slack) => (value, !range.misses_by_more_than(value, slack)),
        _ => (value, range.holds(value)),
    };
    match kind {
        Kind::Land(range) => ranged(measure::land_percent(&walk.state), range),
        Kind::Biome(channel, range) => ranged(measure::biome_percent(&walk.state)[*channel], range),
        Kind::Islands(range) => ranged(measure::islands(&walk.state, filter.island_min_area) as f64, range),
        Kind::Count { fragment, range } => ranged(matching(placed, fragment).count() as f64, range),
        Kind::Monument { fragment, wanted, min, required, blocked } => {
            let biome_ok = |p: &&Placed| {
                mode != Mode::Final
                    || ((required.is_empty() || required.contains(&p.biome)) && !blocked.contains(&p.biome))
            };
            let n = matching(placed, fragment).filter(biome_ok).count();
            (n as f64, if *wanted { n >= *min } else { n == 0 })
        }
        Kind::Spacing { fragments, min } => {
            let points: Vec<(f32, f32)> = placed
                .iter()
                .filter(|p| p.path.as_deref().is_some_and(|path| fragments.iter().any(|f| path.contains(f.as_str()))))
                .map(|p| (p.x, p.z))
                .collect();
            let mut nearest = f64::INFINITY;
            for (i, a) in points.iter().enumerate() {
                for b in &points[i + 1..] {
                    nearest = nearest.min(((a.0 - b.0).hypot(a.1 - b.1)) as f64);
                }
            }
            (nearest, nearest >= *min as f64)
        }
    }
}

fn biome_object(shares: &[f64; 5]) -> Value {
    object(catalog::BIOMES.iter().zip(shares).map(|(name, share)| (*name, Value::Number(*share))))
}

/// What a hit is reported with: the final land and biome shares, islands, and placed monuments by
/// display name.
pub fn profile(walk: &Walk, filter: &Filter) -> Value {
    let mut counts: BTreeMap<&'static str, f64> = BTreeMap::new();
    for placed in measure::placed(walk) {
        if let Some(name) = placed.path.as_deref().and_then(catalog::display) {
            *counts.entry(name).or_default() += 1.0;
        }
    }
    object([
        ("landPercentageOfMap", Value::Number(measure::land_percent(&walk.state))),
        ("biomes", biome_object(&measure::biome_percent(&walk.state))),
        ("islands", Value::Number(measure::islands(&walk.state, filter.island_min_area) as f64)),
        ("monuments", object(counts.into_iter().map(|(k, v)| (k, Value::Number(v))))),
    ])
}
