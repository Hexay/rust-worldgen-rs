//! The stage-boundary hook: what a [`super::Driver`] sees between two stages, and how it stops the
//! walk there. Progress reporting and seed-search early exit are both drivers of this one hook.

use super::schedule::Record;
use super::walk::Walk;

/// The walk between two stages: `index` of `records` have run. At `index == records.len()` the
/// last one has, and that final boundary is the only one where every layer is final.
pub struct Boundary<'a> {
    pub index: usize,
    pub records: &'a [Record],
    pub walk: &'a Walk,
}

impl<'a> Boundary<'a> {
    pub fn total(&self) -> usize {
        self.records.len()
    }

    /// The stage about to run.
    pub fn next(&self) -> Option<&'a Record> {
        self.records.get(self.index)
    }

    /// The stage that just ran.
    pub fn last(&self) -> Option<&'a Record> {
        self.index.checked_sub(1).and_then(|i| self.records.get(i))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flow {
    Continue,
    /// Stop before the next stage. The walk returns the outcomes so far; whoever aborted keeps
    /// the reason.
    Abort,
}
