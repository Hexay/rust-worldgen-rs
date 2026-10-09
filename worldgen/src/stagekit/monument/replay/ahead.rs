//! One attempt drawn ahead of the search that will consume it.
//!
//! An attempt takes exactly three draws from the stage stream whatever the prefab and whatever the
//! verdict — the decor components seed themselves from the candidate position — so the stream can
//! be advanced serially into a buffer and everything that reads a map resolved afterwards, in any
//! order. The maps cannot change underneath: the generator holds them borrowed for the whole stage.

use crate::math::seed;
use crate::prefab::decor_component;
use crate::stagekit::monument::placement::{Attempt, Candidate};
use crate::stagekit::monument::stream::Draw;
use crate::terrain::sample::Sampler;
use crate::unity::v3;

use super::{Element, Stage};

enum Verdict {
    Unknown,
    Filtered,
    /// Passed the filter roll; `GetHeight` at the drawn position.
    Height(f32),
}

pub(super) struct Slot {
    x: f32,
    z: f32,
    roll: f32,
    /// The stage seed before `x`, before `z`, before the roll and after it.
    states: [u32; 4],
    /// Prefab-independent, so it survives a search that broke before reaching this slot.
    verdict: Verdict,
    /// For the prefab of the last [`Slot::resolve`]; stale for any other.
    pub(super) attempt: Attempt,
    /// The decor components' draws, kept only for a recording run.
    pub(super) decor: Vec<Draw>,
}

impl Slot {
    pub(super) fn draw(state: &mut u32, bounds: (f32, f32, f32, f32)) -> Slot {
        let (min_x, max_x, min_z, max_z) = bounds;
        let mut states = [*state; 4];
        let x = seed::range_f32(state, min_x, max_x);
        states[1] = *state;
        let z = seed::range_f32(state, min_z, max_z);
        states[2] = *state;
        let roll = seed::value(state);
        states[3] = *state;
        Slot { x, z, roll, states, verdict: Verdict::Unknown, attempt: Attempt::Filtered, decor: Vec::new() }
    }

    pub(super) fn stage_draws(&self) -> [Draw; 3] {
        let draw = |at: usize, result| Draw { before: self.states[at], after: self.states[at + 1], result };
        [draw(0, self.x), draw(1, self.z), draw(2, self.roll)]
    }

    /// The filter roll and `GetHeight` — the prefab-independent part of one `for k` iteration.
    pub(super) fn judge(&mut self, sampler: &Sampler, stage: &Stage) {
        let norm_x = sampler.normalize_x(self.x);
        let norm_z = sampler.normalize_z(self.z);
        let factor = stage.filter.factor(sampler, norm_x, norm_z, true, 0.0);
        self.verdict = if crate::stagekit::placer::pivot_rejects(factor, self.roll) {
            Verdict::Filtered
        } else {
            Verdict::Height(sampler.get_height_norm(norm_x, norm_z))
        };
    }

    /// `ApplyDecorComponents` for `element`, on a slot already judged.
    pub(super) fn decorate(&mut self, sampler: &Sampler, stage: &Stage, element: &Element, recording: bool) {
        debug_assert!(!matches!(self.verdict, Verdict::Unknown));
        self.decor.clear();
        let Verdict::Height(height) = self.verdict else {
            self.attempt = Attempt::Filtered;
            return;
        };
        let mut pos = v3(self.x, height, self.z);
        let pre_decor = pos;
        let mut rot = crate::unity::quat::IDENTITY;
        let mut scale = element.scale;
        let decor = &mut self.decor;
        decor_component::apply(
            element.decor,
            sampler,
            stage.world_seed,
            &mut pos,
            &mut rot,
            &mut scale,
            &mut |before, after, result| {
                if recording {
                    decor.push(Draw { before, after, result });
                }
            },
        );
        self.attempt = Attempt::Candidate(Candidate { pos, rot, scale, dungeon_pos: pre_decor });
    }
}
