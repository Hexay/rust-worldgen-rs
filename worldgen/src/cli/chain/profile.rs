//! Where the chain's wall time and bytes actually go, per stage.
//!
//! `cost` times the twelve stages a seed search runs, from `(seed, size)` alone. This times the
//! whole walk, which is the only driver that runs every ported stage in order — and it splits each
//! one three ways, because two of the three are the harness rather than the port:
//!
//! - **run** — the stage's own `implementation.run`. This is the number that answers "how fast is
//!   the port".
//! - **score** — reading the `-in`/`-out` snapshots back and diffing them. Pure harness cost. It is
//!   reported separately rather than subtracted so that a walk whose wall time is 90% file reads
//!   cannot be read as a slow port.
//! - **patch** — reconstituting state from the capture for a stage with no implementation. Also
//!   harness, and it shrinks as coverage grows.
//!
//! `churn` is bytes handed out by the allocator during the stage, not bytes held — see
//! [`worldgen::runtime::mem::churn`] for why the two are worth separating. `io` is bytes read off disk while
//! scoring, which is the transfer the harness pays and the port does not.
//!
//! Everything but `run`/`score`/`patch` needs `--features memprofile`; without it the byte columns
//! read `-` rather than zero, since a zero would be a measurement and a dash is an absence.

use worldgen::runtime::mem::format_bytes;
use worldgen::runtime::profile::format_seconds;

pub struct Row {
    pub order: u32,
    pub class: String,
    pub outcome: &'static str,
    pub run: f64,
    pub score: f64,
    pub churn: usize,
    pub calls: usize,
    pub io: u64,
    /// The capture's own `ms` for this order. See [`worldgen::pipeline::Record::game_ms`].
    pub game: f64,
    /// Bytes live when the stage began, and the high-water mark it reached. See [`Mark::held`].
    pub held: (usize, usize),
}

impl Row {
    fn total(&self) -> f64 {
        self.run + self.score
    }

    /// How many times faster than the game, or `None` when the stage did not run or the capture
    /// recorded no time. A patched row has no `run` to compare, and printing `0.0x` for it would
    /// read as an infinitely slow port rather than as an absence.
    fn speedup(&self) -> Option<f64> {
        (self.game > 0.0 && self.run > 0.0).then(|| self.game / 1e3 / self.run)
    }
}

/// A mark to measure a span against. Cheap enough to take unconditionally — two atomic loads and a
/// clock read per stage, against stages that run for milliseconds.
pub struct Mark {
    at: std::time::Instant,
    churn: (usize, usize),
    live: usize,
}

pub fn mark() -> Mark {
    worldgen::runtime::mem::open_span();
    Mark {
        at: std::time::Instant::now(),
        churn: worldgen::runtime::mem::churn().unwrap_or_default(),
        live: worldgen::runtime::mem::live().unwrap_or_default(),
    }
}

impl Mark {
    pub fn seconds(&self) -> f64 {
        self.at.elapsed().as_secs_f64()
    }

    /// Bytes and calls since the mark. `(0, 0)` without the tracking allocator.
    pub fn churn(&self) -> (usize, usize) {
        let (bytes, calls) = worldgen::runtime::mem::churn().unwrap_or_default();
        (bytes.saturating_sub(self.churn.0), calls.saturating_sub(self.churn.1))
    }

    /// Bytes live when the span opened, and the span's own high-water mark.
    pub fn held(&self) -> (usize, usize) {
        (self.live, worldgen::runtime::mem::span_peak().unwrap_or_default())
    }
}

#[derive(Default)]
pub struct Chart {
    pub enabled: bool,
    rows: Vec<Row>,
}

impl Chart {
    pub fn new(enabled: bool) -> Self {
        Chart { enabled, rows: Vec::new() }
    }

    pub fn push(&mut self, row: Row) {
        if self.enabled {
            self.rows.push(row);
        }
    }

    /// Stages costing at least `floor` seconds, slowest first, then a folded row for the tail.
    ///
    /// Folded rather than truncated: a walk where 60 stages each cost 3 ms is a different finding
    /// from one where 59 cost nothing and one costs 180 ms, and a `top N` list shows the same thing
    /// for both.
    pub fn table(&self, floor: f64) -> String {
        if !self.enabled || self.rows.is_empty() {
            return String::new();
        }
        let mut rows: Vec<&Row> = self.rows.iter().collect();
        rows.sort_by(|a, b| b.total().partial_cmp(&a.total()).unwrap_or(std::cmp::Ordering::Equal));

        let tracking = worldgen::runtime::mem::churn().is_some();
        let mut out = format!(
            "\n  {:>5} {:<28} {:>9} {:>9} {:>9} {:>7} {:>10} {:>8} {:>10}   outcome\n",
            "order", "stage", "run", "game", "score", "vs game", "churn", "allocs", "io"
        );
        let (shown, folded): (Vec<&Row>, Vec<&Row>) =
            rows.iter().partition(|row| row.total() >= floor);
        for row in &shown {
            out.push_str(&format!(
                "  {:>5} {:<28} {:>9} {:>9} {:>9} {:>7} {:>10} {:>8} {:>10}   {}\n",
                row.order,
                row.class,
                format_seconds(row.run),
                format_seconds(row.game / 1e3),
                format_seconds(row.score),
                row.speedup().map_or("-".into(), |x| format!("{x:.2}x")),
                bytes_or_dash(row.churn, tracking),
                if tracking { row.calls.to_string() } else { "-".into() },
                format_bytes(row.io as usize),
                row.outcome
            ));
        }
        if !folded.is_empty() {
            let run: f64 = folded.iter().map(|row| row.run).sum();
            let score: f64 = folded.iter().map(|row| row.score).sum();
            let churn: usize = folded.iter().map(|row| row.churn).sum();
            let calls: usize = folded.iter().map(|row| row.calls).sum();
            let io: u64 = folded.iter().map(|row| row.io).sum();
            let game: f64 = folded.iter().map(|row| row.game).sum();
            out.push_str(&format!(
                "  {:>5} {:<28} {:>9} {:>9} {:>9} {:>7} {:>10} {:>8} {:>10}\n",
                "",
                format!("{} stages under {}", folded.len(), format_seconds(floor)),
                format_seconds(run),
                format_seconds(game / 1e3),
                format_seconds(score),
                "",
                bytes_or_dash(churn, tracking),
                if tracking { calls.to_string() } else { "-".into() },
                format_bytes(io as usize),
            ));
        }
        out.push_str(&self.totals(tracking));
        out
    }

    /// The stages that held the most memory, tallest first, split into inherited and own.
    ///
    /// `carried` is what was already live when the stage began — the walk's resident baseline, which
    /// nothing inside that stage can fix. `added` is its own working set. A peak that is nearly all
    /// carried is a retention problem and a peak that is one tall `added` is a stage problem; the
    /// two fixes have nothing in common, and `mem::peak` alone cannot tell them apart.
    pub fn peaks(&self, top: usize) -> String {
        if !self.enabled || worldgen::runtime::mem::peak().is_none() {
            return String::new();
        }
        let mut rows: Vec<&Row> = self.rows.iter().filter(|row| row.held.1 > 0).collect();
        rows.sort_by_key(|row| std::cmp::Reverse(row.held.1));

        let mut out = format!(
            "\n  {:>5} {:<28} {:>10} {:>10} {:>10}   what it held\n",
            "order", "stage", "carried", "added", "peak"
        );
        for row in rows.iter().take(top) {
            out.push_str(&format!(
                "  {:>5} {:<28} {:>10} {:>10} {:>10}\n",
                row.order,
                row.class,
                format_bytes(row.held.0),
                format_bytes(row.held.1.saturating_sub(row.held.0)),
                format_bytes(row.held.1),
            ));
        }
        // The baseline the walk never gives back. Minimum over the last quarter rather than the
        // final stage's, so one stage that frees a scratch buffer on entry does not read as the
        // whole walk having released it — and over stages that RAN, since a patched stage never
        // opened a span and its zero would win the minimum every time.
        let ran: Vec<usize> = self.rows.iter().filter(|row| row.run > 0.0).map(|r| r.held.0).collect();
        let resident = ran[ran.len().saturating_sub(ran.len() / 4 + 1)..].iter().min().copied();
        out.push_str(&format!(
            "\n  resident across the last quarter of the walk: {} — nothing releases it\n",
            resident.map_or("-".into(), format_bytes)
        ));
        out
    }

    fn totals(&self, tracking: bool) -> String {
        let run: f64 = self.rows.iter().map(|row| row.run).sum();
        let score: f64 = self.rows.iter().map(|row| row.score).sum();
        let churn: usize = self.rows.iter().map(|row| row.churn).sum();
        let io: u64 = self.rows.iter().map(|row| row.io).sum();
        let wall = run + score;
        // The game total covers EVERY row, including the ones the port patched rather than ran, so
        // it is the cost of the whole generation and not of the ported subset. Compared against a
        // `run` that only covers what ran, it flatters the port — which is why the two are printed
        // as separate facts and never divided into a headline number.
        let game: f64 = self.rows.iter().map(|row| row.game).sum::<f64>() / 1e3;
        let ran: f64 = self.rows.iter().filter(|row| row.run > 0.0).map(|row| row.game).sum::<f64>() / 1e3;
        let mut out = format!(
            "\n  port compute {}, harness score {} ({:.0}% of the walk), disk read {}\n  \
             the game spent {} on the stages the port ran, {} on all {} rows\n",
            format_seconds(run),
            format_seconds(score),
            if wall > 0.0 { 100.0 * score / wall } else { 0.0 },
            format_bytes(io as usize),
            format_seconds(ran),
            format_seconds(game),
            self.rows.len(),
        );
        if tracking {
            // Churn is what the walk had to write; peak is what the machine had to hold. Printed
            // together because a fix that moves one often leaves the other where it was.
            out.push_str(&format!(
                "  allocator handed out {}, peak live {}\n",
                format_bytes(churn),
                worldgen::runtime::mem::peak().map_or("-".into(), format_bytes),
            ));
        } else {
            out.push_str("  churn/allocs unmeasured — rebuild with --features memprofile\n");
        }
        out
    }
}

fn bytes_or_dash(bytes: usize, tracking: bool) -> String {
    if tracking { format_bytes(bytes) } else { "-".into() }
}
