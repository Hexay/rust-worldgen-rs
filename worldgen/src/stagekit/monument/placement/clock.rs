//! Where one search's wall time goes. Summed in locals and reported once per stage, because
//! `profile::Shared` takes a lock per record and a search makes millions of calls.

use std::time::{Duration, Instant};

use super::Funnel;
use crate::runtime::profile::Shared;

#[derive(Clone, Copy, Debug, Default)]
pub struct Clock {
    pub(crate) enabled: bool,
    /// The generator's side: draws, `SpawnFilter`, height and decor.
    pub(crate) attempt: Duration,
    /// Wall time of the probe and the walk. The four below are parts of it, but summed over
    /// workers — in a probed batch they are CPU time and can exceed it.
    pub(crate) evaluate: Duration,
    pub(crate) distance: Duration,
    pub(crate) filters: Duration,
    pub(crate) anchors: Duration,
    pub(crate) placement: Duration,
}

impl Clock {
    pub(crate) fn time<T>(enabled: bool, into: &mut Duration, body: impl FnOnce() -> T) -> T {
        if !enabled {
            return body();
        }
        let started = Instant::now();
        let value = body();
        *into += started.elapsed();
        value
    }

    /// Folds in the gate phases a worker timed.
    pub(crate) fn absorb(&mut self, other: &Clock) {
        self.distance += other.distance;
        self.filters += other.filters;
        self.anchors += other.anchors;
        self.placement += other.placement;
    }

    /// One line for this stage and one profile row per phase, each over the arrivals it served.
    pub(crate) fn report(&self, profile: &Shared, funnel: &Funnel) {
        if !self.enabled {
            return;
        }
        let rows = [
            ("monument: attempt", self.attempt, funnel.attempts),
            ("monument: evaluate", self.evaluate, funnel.candidates),
            ("monument: evaluate distance", self.distance, funnel.candidates),
            ("monument: evaluate filters", self.filters, funnel.beat_best),
            ("monument: evaluate anchors", self.anchors, funnel.past_filters),
            ("monument: evaluate CheckPlacement", self.placement, funnel.past_anchors),
        ];
        for (pass, spent, elements) in rows {
            profile.add(pass, spent.as_secs_f64(), elements);
        }
        let ms = |spent: Duration| spent.as_secs_f64() * 1e3;
        crate::say!(
            "  clock   attempt {:.1} ms / evaluate {:.1} ms (distance {:.1} / filters {:.1} / \
             anchors {:.1} / placement {:.1})",
            ms(self.attempt), ms(self.evaluate), ms(self.distance), ms(self.filters),
            ms(self.anchors), ms(self.placement),
        );
    }
}
