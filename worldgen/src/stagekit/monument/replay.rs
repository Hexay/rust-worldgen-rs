//! Replaying a `PlaceMonuments` instance against its recorded `SeedRandom` stream.
//!
//! Nothing after the decor components draws: `GetDistanceInfo`, the terrain gates and
//! `CheckPlacement` are all deterministic. So the whole draw stream of a monument stage is
//! predictable from the candidate generator, the `SpawnFilter`, `GetHeight` and the decor
//! components alone — no GJK, no OBB, no placement scoring.
//!
//! But the converse is not true, and that is why this is a [`Generator`] pulled by
//! [`crate::stagekit::monument::placement::run`] rather than a list computed up front. How many attempts a prefab
//! spends before the loop breaks depends on which candidate it *accepts*, so the length of each
//! prefab's run of draws is a consequence of the scoring. Precomputing candidates hides that: it
//! matches the stream for any scoring at all as long as the capture ends first. Pulling them makes
//! the stream an oracle for the break points too. The generator does draw ahead of the search —
//! see [`ahead`] — but a draw is only logged once the search consumes its attempt.
//!
//! A mismatch is reported at the first divergent draw rather than as a count, because the stream
//! is a chain: one wrong draw invalidates everything after it, so a percentage would be noise.

use crate::prefab::decor_component::DecorComponent;
use crate::runtime::par::Par;
use crate::stagekit::monument::placement::{Attempt, Candidate, Source};
use crate::stagekit::monument::stream::Draw;
use crate::terrain::sample::{Maps, Sampler};
use crate::prefab::spawnfilter::SpawnFilter;
use crate::terrain::Terrain;

mod ahead;

/// Below this many slots a fan-out's wake costs more than resolving them inline.
const FAN_OUT_MIN: usize = 4096;

/// How many slots a refill judges: the first, and the size it quadruples to. Small first so a
/// stage of a few hundred attempts does not pay for sixteen thousand.
const LOOKAHEAD_MIN: usize = 256;
const LOOKAHEAD_MAX: usize = 16384;

/// One loaded prefab, in the order [`crate::prefab::order::arrange`] put them. Only the two fields
/// that steer the RNG live here; the bounds and priority that steer the score are
/// [`crate::stagekit::monument::placement::Prefab`]'s.
pub struct Element<'a> {
    pub decor: &'a [DecorComponent],
    /// The prefab's `transform.localScale`, which the decor offset and scale components read.
    pub scale: crate::unity::Vec3,
}

pub struct Stage<'a> {
    /// `WorldSetup`'s per-stage seed — `(uint)(World.Seed + i)`, reported as `seedIn`, already
    /// advanced past `Shuffle` by [`crate::prefab::order::arrange`].
    pub seed: u32,
    pub world_seed: u32,
    pub filter: SpawnFilter,
    pub elements: &'a [Element<'a>],
}

pub struct Report {
    pub matched: usize,
    pub total: usize,
    /// Every draw the port made, which exceeds `total` when the recording was capped short of the
    /// stage — or when the port overdrew; only the caller knows the cap that tells them apart.
    pub drawn: usize,
    pub(crate) attempts: usize,
    pub(crate) first_bad: Option<(usize, String)>,
    /// Every candidate that passed the filter roll, after the decor components ran. The scoring
    /// gates that pick the survivors need `GetDistanceInfo`, but `x` and `z` are already final
    /// here — nothing downstream moves them — so a placed monument can be matched back to its
    /// candidate on those two alone.
    pub accepted: Vec<Candidate>,
}

/// Produces attempts in the order the caller consumes them, recording every consumed draw.
pub struct Generator<'a> {
    stage: &'a Stage<'a>,
    maps: Maps<'a>,
    par: Par,
    bounds: (f32, f32, f32, f32),
    /// The stage seed after the last slot of `ahead` — past what the search has consumed.
    state: u32,
    /// Drawn but not yet consumed, from `cursor` on. See [`ahead`].
    ahead: Vec<ahead::Slot>,
    cursor: usize,
    lookahead: usize,
    /// The first `keep` draws, for [`Self::finish`] to diff against a recording that long. Empty
    /// under [`Self::unbounded`] — a full instance draws millions of times, and a chained run has no
    /// recording to compare them against.
    predicted: Vec<Draw>,
    keep: usize,
    recording: bool,
    /// Every draw made, kept or not.
    drawn: usize,
    attempts: usize,
    /// Only [`Self::finish`] reads this, and only a recording run can call it — an unbounded run
    /// would otherwise push a `Candidate` per surviving attempt for nothing. Guarded by `recording`
    /// for the same reason `predicted` is.
    accepted: Vec<Candidate>,
}

impl<'a> Generator<'a> {
    /// The replay's generator: runs the whole stage, as [`Self::unbounded`] does, and keeps the
    /// first `recorded` draws to diff.
    ///
    /// Must not stop at `recorded`: the draw recording (`-MonumentLimit`) and the score stream are
    /// capped separately, and the score stream usually reaches much further.
    pub fn new(stage: &'a Stage<'a>, terrain: &Terrain, sampler: &Sampler<'a>, par: Par, recorded: usize) -> Self {
        Generator {
            predicted: Vec::with_capacity(recorded),
            keep: recorded,
            ..Self::bare(stage, terrain, sampler, par, true)
        }
    }

    /// The generator a chained run needs: the game's own `8 × 10 000` bound and no draw log.
    pub(crate) fn unbounded(stage: &'a Stage<'a>, terrain: &Terrain, sampler: &Sampler<'a>, par: Par) -> Self {
        Self::bare(stage, terrain, sampler, par, false)
    }

    fn bare(stage: &'a Stage<'a>, terrain: &Terrain, sampler: &Sampler<'a>, par: Par, recording: bool) -> Self {
        Generator {
            stage,
            maps: sampler.maps(),
            par,
            ahead: Vec::new(),
            cursor: 0,
            lookahead: LOOKAHEAD_MIN,
            bounds: (
                terrain.position.x,
                terrain.position.x + terrain.extent.x,
                terrain.position.z,
                terrain.position.z + terrain.extent.z,
            ),
            state: stage.seed,
            predicted: Vec::new(),
            keep: 0,
            recording,
            drawn: 0,
            attempts: 0,
            accepted: Vec::new(),
        }
    }

    /// Diffs everything drawn against the recording. Consumes the generator: the draws are only
    /// meaningful as a whole chain.
    pub fn finish(self, draws: &[Draw]) -> Report {
        let mut matched = 0usize;
        let mut first_bad = None;
        for (at, (want, got)) in draws.iter().zip(&self.predicted).enumerate() {
            if want.before == got.before
                && want.after == got.after
                && want.result.to_bits() == got.result.to_bits()
            {
                matched += 1;
                continue;
            }
            first_bad.get_or_insert_with(|| {
                (
                    at,
                    format!(
                        "want seed {} -> {} = {:e}  got seed {} -> {} = {:e}",
                        want.before, want.after, want.result, got.before, got.after, got.result
                    ),
                )
            });
        }
        Report {
            matched,
            total: draws.len(),
            drawn: self.drawn,
            attempts: self.attempts,
            accepted: self.accepted,
            first_bad,
        }
    }
}

impl Source for Generator<'_> {
    fn peek(&mut self, index: usize, count: usize, into: &mut Vec<Attempt>) -> bool {
        let Some(element) = self.stage.elements.get(index) else { return false };
        let (maps, stage, recording, par) = (self.maps, self.stage, self.recording, self.par);
        let fan_out = move |len: usize| if len < FAN_OUT_MIN { Par::new(1) } else { par };
        // Compacted only when the buffer has to grow anyway, so a short peek moves nothing.
        if self.cursor + count > self.ahead.len() {
            self.ahead.drain(..self.cursor);
            self.cursor = 0;
            let judged = self.ahead.len();
            // Past `count` on purpose: a verdict is never wasted on a break, only at stage end,
            // and judging a whole lookahead at once is what makes the fan-out worth its wake.
            let target = count.max(self.lookahead);
            self.lookahead = (self.lookahead * 4).min(LOOKAHEAD_MAX);
            while self.ahead.len() < target {
                self.ahead.push(ahead::Slot::draw(&mut self.state, self.bounds));
            }
            let fresh = &mut self.ahead[judged..];
            fan_out(fresh.len()).map1(fresh, 1, |_, part| {
                let sampler = maps.sampler();
                part.iter_mut().for_each(|slot| slot.judge(&sampler, stage));
            });
        }
        let slots = &mut self.ahead[self.cursor..self.cursor + count];
        fan_out(count).map1(slots, 1, |_, part| {
            let sampler = maps.sampler();
            for slot in part {
                slot.decorate(&sampler, stage, element, recording);
            }
        });
        into.clear();
        into.extend(slots.iter().map(|slot| slot.attempt));
        true
    }

    fn consume(&mut self, count: usize) {
        let (predicted, keep, drawn) = (&mut self.predicted, self.keep, &mut self.drawn);
        for slot in &mut self.ahead[self.cursor..self.cursor + count] {
            // The recorded order: x, z, roll, then that attempt's decor draws.
            for draw in slot.stage_draws().into_iter().chain(slot.decor.drain(..)) {
                keep_draw(predicted, keep, drawn, draw);
            }
            if let (true, Attempt::Candidate(candidate)) = (self.recording, slot.attempt) {
                self.accepted.push(candidate);
            }
        }
        self.attempts += count;
        self.cursor += count;
    }
}

fn keep_draw(predicted: &mut Vec<Draw>, keep: usize, drawn: &mut usize, draw: Draw) {
    if *drawn < keep {
        predicted.push(draw);
    }
    *drawn += 1;
}

/// Checks the seed [`crate::prefab::order::arrange`] left against the one the recording started from.
///
/// `Shuffle` draws from the *integer* overload, which the trace deliberately does not hook, so the
/// recorded stream begins already advanced. Every permutation of n elements consumes the same 2n
/// draws, so this pins the element **count** and nothing about the order — the order is what the
/// score stream's prefabId column is for.
pub fn check_shuffle(state: u32, first: Option<&Draw>, elements: usize) -> bool {
    let Some(first) = first else { return true };
    if state == first.before {
        return true;
    }
    crate::say!(
        "  shuffle: {elements} elements leave seed {state}, but the stream resumes at {}",
        first.before
    );
    false
}

impl Report {
    pub fn print(&self) {
        let share = self.matched as f64 * 100.0 / self.total.max(1) as f64;
        crate::say!("  {} attempts, {} passed the filter roll", self.attempts, self.accepted.len());
        crate::say!("  draws matched {} / {} ({share:.3}%)", self.matched, self.total);
        if self.drawn != self.total {
            crate::say!("  {} recorded draws, the port drew {}", self.total, self.drawn);
        }
        match &self.first_bad {
            None => crate::say!("  EXACT"),
            Some((at, detail)) => crate::say!("  first divergence at draw {at}: {detail}"),
        }
    }
}
