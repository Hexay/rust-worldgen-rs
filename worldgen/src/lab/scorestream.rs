//! Scoring the port's candidate scores against `MAPX_MONUMENT_SCORE`'s stream.
//!
//! The stream is to the scoring gates what the draw stream is to the candidate generator: one
//! record per candidate that cleared the three distance minimums, carrying the distances that
//! decided it, the score, the running best, and whether it was admitted. That turns
//! `GetDistanceInfo`, the sqrt round trip and the priority base into individually measurable
//! steps, where the final placements can only say the stage as a whole came out wrong.
//!
//! A miss is reported at the **first** divergent record rather than as a percentage. Acceptance
//! feeds back into how many candidates are drawn at all (see [`worldgen::stagekit::monument::placement`]), so a
//! percentage over a stream that has already gone out of step counts noise.

use std::fs;
use std::path::Path;

use worldgen::stagekit::monument::placement::Scored;
use worldgen::unity::quat::{quat, Quat};
use worldgen::unity::{v3, Vec3};

/// The current record. Captures made before `rot`/`scale` were added are 44 bytes and are read with
/// those two left at their identity values — a trace that predates a field cannot be made to test
/// it, and silently reading the shorter record as the longer one would misalign every field.
const RECORD: usize = 72;
const RECORD_WITHOUT_TRANSFORM: usize = 44;

// Every field of the record is decoded; not all are scored yet.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug)]
pub struct Record {
    pub prefab_id: u32,
    /// The candidate index within one prefab attempt, or -1 if the probe could not anchor it.
    pub k: i32,
    pub pos: Vec3,
    /// `ApplyDecorComponents`' outputs. `None` on a capture that predates them.
    pub transform: Option<(Quat, Vec3)>,
    pub min_same_type: f32,
    pub min_different_type: f32,
    pub min_dungeon_entrance: f32,
    pub score: i32,
    pub best_before: i32,
    pub accepted: bool,
}

pub fn read(path: &Path) -> Result<Vec<Record>, String> {
    let bytes = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let size = if bytes.len() % RECORD == 0 {
        RECORD
    } else if bytes.len() % RECORD_WITHOUT_TRANSFORM == 0 {
        RECORD_WITHOUT_TRANSFORM
    } else {
        return Err(format!("{}: {} bytes is not a whole number of records", path.display(), bytes.len()));
    };
    Ok(bytes
        .chunks_exact(size)
        .map(|record| {
            let u = |at: usize| {
                u32::from_le_bytes([record[at], record[at + 1], record[at + 2], record[at + 3]])
            };
            let f = |at: usize| f32::from_bits(u(at));
            // Identical up to `pos`; the distances and the verdict follow rot/scale in the new
            // layout and follow `pos` directly in the old one.
            let tail = if size == RECORD { 48 } else { 20 };
            Record {
                prefab_id: u(0),
                k: u(4) as i32,
                pos: v3(f(8), f(12), f(16)),
                transform: (size == RECORD)
                    .then(|| (quat(f(20), f(24), f(28), f(32)), v3(f(36), f(40), f(44)))),
                min_same_type: f(tail),
                min_different_type: f(tail + 4),
                min_dungeon_entrance: f(tail + 8),
                score: u(tail + 12) as i32,
                best_before: u(tail + 16) as i32,
                accepted: u(tail + 20) != 0,
            }
        })
        .collect())
}

pub struct Report {
    pub matched: usize,
    pub total: usize,
    pub predicted: usize,
    pub first_bad: Option<(usize, String)>,
}

/// Compares field by field so a miss names the step. The distances come straight out of
/// [`worldgen::unity::gjk`], the score from the two `RoundToInt`s above them, and `accepted` from everything
/// after — so which field diverges first localises the fault without a blame table.
///
/// `ids` maps a predicted record's prefab slot to the id the game would have written, which is the
/// only check on [`worldgen::prefab::order`]: every permutation of a folder consumes the same number of
/// shuffle draws, so the draw stream cannot see the order at all. It is tested **first**, because a
/// wrong order makes every field below it wrong for uninteresting reasons.
pub fn score(recorded: &[Record], predicted: &[Scored], ids: &[u32]) -> Report {
    let mut matched = 0usize;
    let mut first_bad = None;

    for (at, (want, got)) in recorded.iter().zip(predicted).enumerate() {
        let bits = |value: f32| value.to_bits();
        let got_id = ids.get(got.prefab).copied().unwrap_or(0);
        let disagreement = if want.prefab_id != got_id {
            Some(format!(
                "prefab: want id {} got id {} (slot {}) — load order disagrees",
                want.prefab_id, got_id, got.prefab
            ))
        } else if bits(want.pos.x) != bits(got.pos.x)
            || bits(want.pos.y) != bits(got.pos.y)
            || bits(want.pos.z) != bits(got.pos.z)
        {
            // `y` is compared too, and it is the one that matters: `x`/`z` come straight from the
            // draw stream, which is already checked, while `y` is GetHeight plus whatever the decor
            // components did to it — and it feeds the OBB behind every distance below.
            Some(format!(
                "candidate position: want ({}, {}, {}) got ({}, {}, {})",
                want.pos.x, want.pos.y, want.pos.z, got.pos.x, got.pos.y, got.pos.z
            ))
        } else if let Some(detail) = want.transform.and_then(|(rot, scale)| {
            // Before the distances, because both are inputs to the OBB every distance comes from:
            // a one-ulp rotation surfaces as a one-ulp distance with nothing to attribute it to.
            let rot_bad = [
                (rot.x, got.rot.x),
                (rot.y, got.rot.y),
                (rot.z, got.rot.z),
                (rot.w, got.rot.w),
            ]
            .iter()
            .any(|(a, b)| bits(*a) != bits(*b));
            let scale_bad = [
                (scale.x, got.scale.x),
                (scale.y, got.scale.y),
                (scale.z, got.scale.z),
            ]
            .iter()
            .any(|(a, b)| bits(*a) != bits(*b));
            match (rot_bad, scale_bad) {
                (true, _) => Some(format!(
                    "candidate rotation: want ({}, {}, {}, {}) got ({}, {}, {}, {})",
                    rot.x, rot.y, rot.z, rot.w, got.rot.x, got.rot.y, got.rot.z, got.rot.w
                )),
                (_, true) => Some(format!(
                    "candidate scale: want ({}, {}, {}) got ({}, {}, {})",
                    scale.x, scale.y, scale.z, got.scale.x, got.scale.y, got.scale.z
                )),
                _ => None,
            }
        }) {
            Some(detail)
        } else if bits(want.min_same_type) != bits(got.min_same_type) {
            Some(format!(
                "minDistanceSameType: want {} got {} ({} ulp)",
                want.min_same_type,
                got.min_same_type,
                bits(want.min_same_type).abs_diff(bits(got.min_same_type))
            ))
        } else if bits(want.min_different_type) != bits(got.min_different_type) {
            Some(format!(
                "minDistanceDifferentType: want {} got {} ({} ulp)",
                want.min_different_type,
                got.min_different_type,
                bits(want.min_different_type).abs_diff(bits(got.min_different_type))
            ))
        } else if want.score != got.score {
            Some(format!("score: want {} got {}", want.score, got.score))
        } else if want.best_before != got.best {
            Some(format!("running best: want {} got {}", want.best_before, got.best))
        } else if want.accepted != got.accepted {
            Some(format!("accepted: want {} got {}", want.accepted, got.accepted))
        } else {
            None
        };

        match disagreement {
            None => matched += 1,
            Some(detail) => {
                first_bad.get_or_insert((at, detail));
            }
        }
    }

    Report { matched, total: recorded.len(), predicted: predicted.len(), first_bad }
}

impl Report {
    pub fn print(&self) {
        let share = self.matched as f64 * 100.0 / self.total.max(1) as f64;
        println!("  scores matched {} / {} ({share:.3}%)", self.matched, self.total);
        if self.predicted != self.total {
            // The loop breaks early on acceptance, so a length difference is itself a finding:
            // the port admitted a different candidate, not merely a differently-scored one.
            println!("  {} recorded candidates, {} predicted", self.total, self.predicted);
        }
        match &self.first_bad {
            None if self.predicted == self.total => println!("  EXACT"),
            None => println!("  no field disagreed over the shorter stream"),
            Some((at, detail)) => println!("  first divergence at candidate {at}: {detail}"),
        }
    }
}
