//! Scoring `segmentsTotal` against the probe's `dungeon.json`.
//!
//! The stage's map delta is a thin oracle — a few hundred topology cells from
//! `TerrainTopologyAdd`s, which constrains *where* segments landed but not how many there are or
//! which prefab each is. The segment list constrains all of it, and is strictly richer than
//! `prefabs.json`: the world dump keeps only segments with a non-null prefab, so the entrance start
//! segment — the one every socket match grows from — is invisible there, and it keeps none of
//! `score`, `cost` or `floor`.
//!
//! Position and rotation are compared **bit for bit**. These are not sampled quantities: they come
//! out of `Quaternion.FromToRotation` and a socket transform, so an ulp of drift is a transcription
//! error, not noise. `linkId` is compared by identity rather than value for the reason
//! [`crate::stagekit::dungeon::base_dump`] gives — two segments from one prefab share one component,
//! and the count limits compare by reference.

use crate::stagekit::dungeon::base_dump::DumpedSegment;
use crate::unity::quat::Quat;
use crate::unity::Vec3;

/// One port segment with its indices resolved, so scoring does not need the `World` borrow.
pub(crate) struct Actual {
    pub(crate) position: Vec3,
    pub(crate) rotation: Quat,
    pub(crate) prefab_id: Option<u32>,
    pub(crate) link_id: Option<i64>,
    pub(crate) score: i32,
    pub(crate) cost: i32,
    pub(crate) floor: i32,
}

pub(crate) struct Summary {
    pub(crate) total: usize,
    pub(crate) matched: usize,
    /// Segments with no prefab — the entrance start segments. Counted separately because a scorer
    /// that silently dropped them would still report 100% on everything it did compare.
    pub(crate) starts: usize,
    pub(crate) failures: Vec<String>,
    /// Whether every failure was a sign-of-zero the capture cannot record. The caller degrades on
    /// this rather than the scorer, so `is_exact` keeps saying no — see [`zero_sign_note`].
    pub(crate) only_zero_signs: bool,
}

impl Summary {
    pub(crate) fn is_exact(&self) -> bool {
        self.failures.is_empty() && self.matched == self.total
    }
}

/// Labels the one difference `dungeon.json` provably cannot arbitrate: **the probe cannot record a
/// negative zero.**
///
/// `Trace.WriteJson` is `JsonConvert.SerializeObject`, and Newtonsoft on the game's .NET
/// Framework-era Mono formats `-0f` through `ToString("R")`, which drops the sign. So a component
/// whose true value is `-0.0` is recorded as `0.0`, in the stage's *inputs* (socket local
/// rotations) as much as in its output.
///
/// This is a note, not a tolerance — the pair still counts as a failure and `is_exact` still says
/// no; scoring `-0.0 == 0.0` is the equality BIT-EXACT-METHOD §3 forbids. Only a capture whose
/// writer preserves the sign can resolve it.
fn zero_sign_note(equal_by_value: bool) -> &'static str {
    if equal_by_value {
        " [sign of zero only — the probe's JSON writer cannot record -0.0, so this capture cannot \
         arbitrate it; still counted as a miss]"
    } else {
        ""
    }
}

fn bits4(q: Quat) -> [u32; 4] {
    [q.x.to_bits(), q.y.to_bits(), q.z.to_bits(), q.w.to_bits()]
}

fn bits3(v: Vec3) -> [u32; 3] {
    [v.x.to_bits(), v.y.to_bits(), v.z.to_bits()]
}

/// Compare in order. `segmentsTotal` is a list the stage appends to, so index *is* meaning: two
/// runs that place the same segments in a different order are not the same run.
///
/// `links_comparable` is false when `dungeonrules.json` and `dungeon.json` came from different
/// captures. A `linkId` is a **Unity instance id** — assigned per process at load order — so across
/// two runs it is not a wrong value but an untranslatable one, and comparing it scores noise. See
/// [`super::stage::link_rules_path`].
pub(crate) fn report(ours: &[Actual], game: &[DumpedSegment], links_comparable: bool) -> Summary {
    let mut failures = Vec::new();
    let mut only_zero_signs = true;
    let starts = game.iter().filter(|s| s.prefab_id.is_none()).count();

    if ours.len() != game.len() {
        failures.push(format!("segment count: ours {}, game {}", ours.len(), game.len()));
        only_zero_signs = false;
    }

    let mut matched = 0;
    for (index, (a, b)) in ours.iter().zip(game).enumerate() {
        let mut wrong: Vec<String> = Vec::new();
        if bits3(a.position) != bits3(b.position) {
            let by_value = a.position.x == b.position.x
                && a.position.y == b.position.y
                && a.position.z == b.position.z;
            only_zero_signs &= by_value;
            wrong.push(format!(
                "position ours ({}, {}, {}) game ({}, {}, {}){}",
                a.position.x,
                a.position.y,
                a.position.z,
                b.position.x,
                b.position.y,
                b.position.z,
                zero_sign_note(by_value),
            ));
        }
        if bits4(a.rotation) != bits4(b.rotation) {
            let by_value = a.rotation.x == b.rotation.x
                && a.rotation.y == b.rotation.y
                && a.rotation.z == b.rotation.z
                && a.rotation.w == b.rotation.w;
            only_zero_signs &= by_value;
            wrong.push(format!(
                "rotation ours ({}, {}, {}, {}) game ({}, {}, {}, {}){}",
                a.rotation.x,
                a.rotation.y,
                a.rotation.z,
                a.rotation.w,
                b.rotation.x,
                b.rotation.y,
                b.rotation.z,
                b.rotation.w,
                zero_sign_note(by_value),
            ));
        }
        if a.prefab_id != b.prefab_id {
            only_zero_signs = false;
            wrong.push(format!("prefab ours {:?} game {:?}", a.prefab_id, b.prefab_id));
        }
        if links_comparable && a.link_id != b.link_id {
            only_zero_signs = false;
            wrong.push(format!("link ours {:?} game {:?}", a.link_id, b.link_id));
        }
        if (a.score, a.cost, a.floor) != (b.score, b.cost, b.floor) {
            only_zero_signs = false;
            wrong.push(format!(
                "score/cost/floor ours ({}, {}, {}) game ({}, {}, {})",
                a.score, a.cost, a.floor, b.score, b.cost, b.floor
            ));
        }

        if wrong.is_empty() {
            matched += 1;
        } else if failures.len() < 10 {
            failures.push(format!("segment [{index}] {}", wrong.join("; ")));
        }
    }

    Summary {
        total: game.len(),
        matched,
        starts,
        only_zero_signs: only_zero_signs && !failures.is_empty(),
        failures,
    }
}

#[cfg(test)]
mod tests;
