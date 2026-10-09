//! Accumulating pass timer for the stage inner loops.
//!
//! `cost` gives per-stage wall time; this gives the split *inside* one stage, summed over its
//! iterations, which is what says where an optimisation would pay. Off by default: when disabled
//! the wrapper compiles down to the call itself, so the bit-exact path takes no clock reads.
//!
//! Two columns beyond the obvious, both earned during the erosion work (see docs/perf/PERF-EROSION.md):
//!
//! - **ns/elem**, from [`Profile::time_over`]. This is the column that says whether a pass is
//!   vectorised. A pass doing a couple of flops per cell runs at ~0.1 ns/elem when the compiler
//!   vectorised it and ~1 ns/elem when it did not; a pass at 15+ ns/elem is a scalar chain of
//!   divides and square roots. Share-of-total cannot distinguish "expensive because it is big"
//!   from "expensive because it is slow"; this can.
//! - **vs base**, from [`Profile::save`] and [`Profile::load`]. Optimisation work is a sequence of
//!   A/B runs, and eyeballing two tables in a scrollback is how attribution gets lost.
//! - **GB/s and `of ceil`**, from [`Profile::time_moving`] and [`bandwidth::ceiling`]. ns/elem says
//!   whether a pass is vectorised; this says whether vectorising it further could possibly help.
//!   Bytes *moved* is not bytes *held* — `crate::runtime::mem` measures the second and cannot see the first,
//!   which is how a 64 MB array that moves 69 GB reads as a rounding error there and a headline
//!   here.

use std::fs;
use std::io;
use std::path::Path;
use std::time::Instant;

pub(crate) mod bandwidth;
mod table;

#[derive(Clone, Debug)]
pub(crate) struct Pass {
    pub(crate) name: String,
    /// Wall time summed over every call.
    pub(crate) seconds: f64,
    pub(crate) calls: u64,
    /// Elements processed, summed over every call. Zero when the caller did not say.
    pub(crate) elements: u64,
    /// Bytes moved to and from memory, summed over every call. Zero when the caller did not say.
    ///
    /// DECLARED, not measured — the caller counts the arrays its pass streams, the way
    /// `erosion::footprint` counts the arrays it holds. Neighbour reads are deliberately not
    /// counted: three rows of a map is tens of KB and stays in L2, so counting them would inflate
    /// every stencil pass by a factor the hardware never pays.
    pub(crate) bytes: u64,
}

impl Pass {
    /// Nanoseconds per element, or `None` when the caller did not report a count.
    pub(crate) fn per_element(&self) -> Option<f64> {
        (self.elements > 0).then(|| self.seconds * 1e9 / self.elements as f64)
    }

    /// Bytes per second, or `None` when the caller did not report a byte count.
    pub(crate) fn bytes_per_second(&self) -> Option<f64> {
        (self.bytes > 0 && self.seconds > 0.0).then(|| self.bytes as f64 / self.seconds)
    }
}

/// See [`Profile::shared`].
pub struct Shared(std::sync::Mutex<Profile>);

impl Shared {
    /// Runs `body`, adding its wall time to `pass`. Repeated names accumulate.
    pub(crate) fn time<T>(&self, pass: &str, body: impl FnOnce() -> T) -> T {
        self.time_over(pass, 0, body)
    }

    /// [`Shared::time`], also recording the element count for the ns/elem column.
    pub(crate) fn time_over<T>(&self, pass: &str, elements: u64, body: impl FnOnce() -> T) -> T {
        if !self.0.lock().unwrap().enabled {
            return body();
        }
        // The lock is taken only around the bookkeeping, never across `body` — a stage that timed a
        // phase while holding it would serialise nothing today but would be a trap for a caller who
        // later times from inside a chunk.
        let started = Instant::now();
        let value = body();
        let seconds = started.elapsed().as_secs_f64();
        self.0.lock().unwrap().record(pass, seconds, elements, 0);
        value
    }

    /// Adds a duration the caller measured itself — for loops too hot to take the lock per call.
    pub(crate) fn add(&self, pass: &str, seconds: f64, elements: u64) {
        let mut profile = self.0.lock().unwrap();
        if profile.enabled {
            profile.record(pass, seconds, elements, 0);
        }
    }

    pub fn enabled(&self) -> bool {
        self.0.lock().unwrap().enabled
    }

    pub fn table(&self) -> String {
        self.0.lock().unwrap().table(None)
    }
}

#[derive(Default, Clone)]
pub struct Profile {
    enabled: bool,
    passes: Vec<Pass>,
    /// Bytes per second the machine sustains on a pure stream, and the thread count it took.
    /// `None` until [`Profile::measure_ceiling`] runs — the probe is not free, so it is opt-in.
    ceiling: Option<(f64, usize)>,
}

impl Profile {
    pub(crate) fn new(enabled: bool) -> Self {
        Profile { enabled, passes: Vec::new(), ceiling: None }
    }

    /// Measures the machine's streaming bandwidth and keeps it as the denominator for the table's
    /// `of ceil` column. See [`bandwidth::ceiling`] for the 192 MB it allocates while it runs.
    pub fn measure_ceiling(&mut self, par: crate::runtime::par::Par) {
        self.ceiling = Some((bandwidth::ceiling(par), par.threads()));
    }

    pub(crate) fn ceiling(&self) -> Option<f64> {
        self.ceiling.map(|(rate, _)| rate)
    }

    pub(crate) fn ceiling_threads(&self) -> usize {
        self.ceiling.map(|(_, threads)| threads).unwrap_or_default()
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// Runs `body`, adding its wall time to `pass`. Repeated names accumulate.
    pub(crate) fn time<T>(&mut self, pass: &str, body: impl FnOnce() -> T) -> T {
        self.time_over(pass, 0, body)
    }

    /// [`Profile::time`], also recording how many elements the call processed, which is what
    /// makes the ns/elem column possible. Pass the cell count, not the byte count.
    pub(crate) fn time_over<T>(&mut self, pass: &str, elements: u64, body: impl FnOnce() -> T) -> T {
        self.time_moving(pass, elements, 0, body)
    }

    /// [`Profile::time_over`], also declaring the bytes the call streams, which is what makes the
    /// GB/s column possible.
    ///
    /// Declare it at the call site next to the pass, not in a table elsewhere: the count is only
    /// checkable against the arrays in the pass signature, so it has to be readable beside them.
    pub(crate) fn time_moving<T>(
        &mut self,
        pass: &str,
        elements: u64,
        bytes: u64,
        body: impl FnOnce() -> T,
    ) -> T {
        if !self.enabled {
            return body();
        }
        let started = Instant::now();
        let value = body();
        self.record(pass, started.elapsed().as_secs_f64(), elements, bytes);
        value
    }

    fn record(&mut self, pass: &str, seconds: f64, elements: u64, bytes: u64) {
        match self.passes.iter_mut().find(|row| row.name == pass) {
            Some(row) => {
                row.seconds += seconds;
                row.calls += 1;
                row.elements += elements;
                row.bytes += bytes;
            }
            None => self.passes.push(Pass {
                name: pass.to_string(),
                seconds,
                calls: 1,
                elements,
                bytes,
            }),
        }
    }

    /// Passes in the order they were first timed, with their totals.
    pub(crate) fn passes(&self) -> &[Pass] {
        &self.passes
    }

    /// A `Profile` behind a lock, so a caller holding only `&self` can time phases.
    ///
    /// The stage runner hands each stage a `&StageCtx`, and `time` must therefore not need `&mut`.
    /// One stage runs at a time and a phase is timed from the stage's own thread — never from
    /// inside a `par` chunk — so the lock is uncontended and never on a hot path.
    pub fn shared(enabled: bool) -> Shared {
        Shared(std::sync::Mutex::new(Profile::new(enabled)))
    }

    #[cfg(test)]
    pub(crate) fn set_ceiling(&mut self, rate: f64, threads: usize) {
        self.ceiling = Some((rate, threads));
    }

    pub(crate) fn total(&self) -> f64 {
        self.passes.iter().map(|row| row.seconds).sum()
    }

    pub(crate) fn get(&self, name: &str) -> Option<&Pass> {
        self.passes.iter().find(|row| row.name == name)
    }

    /// Tab-separated, one row per pass — diffable, greppable, and readable without a parser.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        let mut text = String::from("# pass\tseconds\tcalls\telements\tbytes\n");
        for row in &self.passes {
            text.push_str(&format!(
                "{}\t{:.9}\t{}\t{}\t{}\n",
                row.name, row.seconds, row.calls, row.elements, row.bytes
            ));
        }
        fs::write(path, text)
    }

    pub fn load(path: &Path) -> io::Result<Profile> {
        let text = fs::read_to_string(path)?;
        let mut passes = Vec::new();
        for line in text.lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty()) {
            let mut columns = line.split('\t');
            let (Some(name), Some(seconds)) = (columns.next(), columns.next()) else {
                continue;
            };
            passes.push(Pass {
                name: name.to_string(),
                seconds: seconds.parse().unwrap_or(0.0),
                calls: columns.next().and_then(|c| c.parse().ok()).unwrap_or(0),
                elements: columns.next().and_then(|c| c.parse().ok()).unwrap_or(0),
                // Absent in baselines saved before the column existed, which is why every column
                // defaults rather than failing the parse.
                bytes: columns.next().and_then(|c| c.parse().ok()).unwrap_or(0),
            });
        }
        Ok(Profile { enabled: true, passes, ceiling: None })
    }

    /// See [`table::render`].
    pub fn table(&self, baseline: Option<&Profile>) -> String {
        table::render(self, baseline)
    }
}

pub fn format_seconds(seconds: f64) -> String {
    match seconds {
        s if s < 1e-3 => format!("{:.0}us", s * 1e6),
        s if s < 1.0 => format!("{:.1}ms", s * 1e3),
        s => format!("{s:.1}s"),
    }
}

#[cfg(test)]
mod tests;
