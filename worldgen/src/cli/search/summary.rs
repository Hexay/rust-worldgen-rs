//! The search tally: the funnel (where candidates were dropped) and throughput.

use std::collections::BTreeMap;
use std::time::Duration;

use worldgen::formats::json::{object, Value};

#[derive(Default)]
pub struct Tally {
    pub candidates: usize,
    pub hits: usize,
    pub errors: usize,
    /// `(boundary index, stage label)` -> drops there, so the table reads in walk order.
    aborts: BTreeMap<(usize, String), usize>,
    terms: BTreeMap<String, usize>,
    /// Candidates that walked past a stage that did not run — their stats miss its effect.
    with_gaps: usize,
    walked_seconds: f64,
    reported: Duration,
}

impl Tally {
    pub fn add(&mut self, line: &Value) {
        self.candidates += 1;
        if line.get("error").is_some() {
            self.errors += 1;
            eprintln!("  ERROR {}", line.to_json());
            return;
        }
        self.walked_seconds += line.get("seconds").map_or(0.0, seconds);
        if line.get("hit") == Some(&Value::Bool(true)) {
            self.hits += 1;
        }
        if !line.get("gaps").map(Value::array).unwrap_or_default().is_empty() {
            self.with_gaps += 1;
        }
        if let Some(rejected) = line.get("rejected").filter(|r| **r != Value::Null) {
            let at = rejected.get("at").and_then(Value::i64).unwrap_or(0) as usize;
            let after = rejected.get("after").and_then(Value::string).unwrap_or("?").to_string();
            *self.aborts.entry((at, after)).or_default() += 1;
            let term = rejected.get("term").and_then(Value::string).unwrap_or("?").to_string();
            *self.terms.entry(term).or_default() += 1;
        }
    }

    pub fn report_every(&mut self, every: Duration, elapsed: Duration) {
        if elapsed >= self.reported + every {
            self.reported = elapsed;
            println!("  .. {} candidates, {} hits, {:.0}/h", self.candidates, self.hits, per_hour(self.candidates, elapsed));
        }
    }

    pub fn summary(&self, elapsed: Duration, jobs: usize, seeds: String) -> Value {
        let aborts = self.aborts.iter().map(|((at, after), n)| {
            object([("at", Value::Number(*at as f64)), ("after", Value::String(after.clone())), ("count", Value::Number(*n as f64))])
        });
        object([("summary", object([
            ("seeds", Value::String(seeds)),
            ("candidates", Value::Number(self.candidates as f64)),
            ("hits", Value::Number(self.hits as f64)),
            ("errors", Value::Number(self.errors as f64)),
            ("withGaps", Value::Number(self.with_gaps as f64)),
            ("aborts", Value::Array(aborts.collect())),
            ("abortsByTerm", object(self.terms.iter().map(|(k, n)| (k.clone(), Value::Number(*n as f64))))),
            ("jobs", Value::Number(jobs as f64)),
            ("seconds", Value::Number(elapsed.as_secs_f64())),
            ("meanCandidateSeconds", Value::Number(self.walked_seconds / (self.candidates - self.errors).max(1) as f64)),
            ("candidatesPerHour", Value::Number(per_hour(self.candidates, elapsed))),
        ]))])
    }

    pub fn table(&self, elapsed: Duration) -> String {
        let mut out = format!("\n  {} candidates, {} hits, {} errors, {} walked past a stage that did not run\n",
            self.candidates, self.hits, self.errors, self.with_gaps);
        out += "  dropped after              stages  count\n";
        for ((at, after), n) in &self.aborts {
            out += &format!("  {after:<40} {at:>4} {n:>6}\n");
        }
        out += &format!("  {:.1}s wall, {:.0} candidates/hour, mean {:.2}s per candidate per worker\n",
            elapsed.as_secs_f64(), per_hour(self.candidates, elapsed),
            self.walked_seconds / (self.candidates - self.errors).max(1) as f64);
        out
    }
}

fn seconds(value: &Value) -> f64 {
    match value {
        Value::Number(n) => *n,
        _ => 0.0,
    }
}

fn per_hour(n: usize, elapsed: Duration) -> f64 {
    n as f64 * 3600.0 / elapsed.as_secs_f64().max(1e-9)
}
