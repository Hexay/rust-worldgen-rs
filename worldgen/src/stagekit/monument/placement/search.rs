//! `PlaceMonuments.TryFindSpawn` — the candidate loop, taken in batches.
//!
//! Within one call the spawns and the gates are fixed and only the running best moves, upward. So
//! a batch's distances and scores are computed ahead in parallel, along with the map-reading gates
//! of every candidate that beats the best *as the batch started* — a superset of those the serial
//! walk will ask about. The walk then applies `score > best` and the funnel exactly as the
//! one-at-a-time loop did, and stops at the same break.

use std::sync::Mutex;

use crate::runtime::par::Par;
use crate::stagekit::monument::distanceinfo::Spawn;
use crate::stagekit::monument::score::DistanceMode;
use crate::terrain::sample::{Maps, Sampler};

use super::clock::Clock;
use super::evaluate::{Measure, Pure, Search};
use super::{Attempt, Instance, Outcome, Source, World};

/// The first batch and the largest. Small first because most searches that break do so early and
/// everything peeked past the break was resolved for nothing; doubling bounds that waste by what
/// the search consumed.
const BATCH_MIN: usize = 64;
const BATCH_MAX: usize = 8192;

/// Below this a batch is walked lazily, as the serial loop was: a fan-out's wake costs more than
/// the batch, and probing inline would only add the work past the break.
const PROBE_MIN: usize = 1024;

#[derive(Clone, Copy)]
struct Probe {
    measure: Measure,
    /// `None` when the score did not beat the batch-start best, so the walk cannot ask.
    pure: Option<Pure>,
}

fn probe(search: &Search, maps: Maps, par: Par, ahead: &[Attempt], best: i32, clock: &mut Clock) -> Vec<Probe> {
    let mut probes = vec![Probe { measure: Measure::Unmeasured, pure: None }; ahead.len()];
    let spent = Mutex::new(Clock::default());
    let timed = clock.enabled;
    par.map1(&mut probes, 1, |start, part| {
        let sampler = maps.sampler();
        let mut clock = Clock { enabled: timed, ..Clock::default() };
        for (k, probe) in part.iter_mut().enumerate() {
            let Attempt::Candidate(candidate) = ahead[start + k] else { continue };
            probe.measure = search.measure(candidate, &mut clock);
            if matches!(probe.measure, Measure::Scored { score, .. } if score > best) {
                probe.pure = Some(search.pure_gates(&sampler, candidate, &mut clock));
            }
        }
        if timed {
            spent.lock().unwrap().absorb(&clock);
        }
    });
    clock.absorb(&spent.into_inner().unwrap());
    probes
}

/// `PlaceMonuments.TryFindSpawn`. The running best starts at `int.MinValue` rather than 0, so the
/// *first* scored candidate always clears the score gate; the minimum distances and
/// `CheckPlacement` options are parameters rather than fields.
///
/// `Ok(None)` is "no spawn found"; `Err(())` is the source having no such prefab, which unwinds the
/// run.
#[allow(clippy::too_many_arguments, clippy::result_unit_err)]
pub(super) fn try_find_spawn(
    search: Search,
    index: usize,
    sampler: &Sampler,
    world: World,
    instance: &Instance,
    world_size: f32,
    attempts: usize,
    par: Par,
    outcome: &mut Outcome,
    source: &mut impl Source,
) -> Result<Option<(Spawn, i32)>, ()> {
    // `num2 = int.MinValue`, not 0 — the observable difference, and the probe records it as
    // `bestBefore` on every first candidate of a prefab.
    let mut best = i32::MIN;
    let mut item: Option<Spawn> = None;
    let mut accepted_count = 0i32;
    let timed = outcome.clock.enabled;

    let mut ahead: Vec<Attempt> = Vec::new();
    let (mut left, mut batch) = (attempts, BATCH_MIN);
    while left > 0 {
        let count = batch.min(left);
        if !Clock::time(timed, &mut outcome.clock.attempt, || source.peek(index, count, &mut ahead)) {
            return Err(());
        }
        let started = timed.then(std::time::Instant::now);
        let probes = (count >= PROBE_MIN)
            .then(|| probe(&search, sampler.maps(), par, &ahead, best, &mut outcome.clock));
        let mut used = 0usize;
        let mut done = false;
        for (at, attempt) in ahead.iter().enumerate() {
            used += 1;
            let Attempt::Candidate(candidate) = *attempt else {
                outcome.funnel.filtered += 1;
                continue;
            };
            let (measure, pure) = match &probes {
                Some(probes) => (probes[at].measure, probes[at].pure),
                None => (search.measure(candidate, &mut outcome.clock), None),
            };
            let Some((score, spawn)) =
                search.settle(index, candidate, measure, pure, sampler, world, world_size, best, outcome)
            else {
                continue;
            };
            best = score;
            item = Some(spawn);
            accepted_count += 1;
            if accepted_count >= instance.individual_candidates
                || instance.settings.distance_different_type == DistanceMode::Any
            {
                done = true;
                break;
            }
        }
        if let Some(started) = started {
            outcome.clock.evaluate += started.elapsed();
        }
        outcome.funnel.attempts += used as u64;
        Clock::time(timed, &mut outcome.clock.attempt, || source.consume(used));
        if done {
            break;
        }
        left -= used;
        batch = (batch * 2).min(BATCH_MAX);
    }
    Ok(item.map(|spawn| (spawn, best)))
}
