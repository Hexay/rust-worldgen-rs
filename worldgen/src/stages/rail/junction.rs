//! `RailJunction` (new in build 25675327) — reshapes the ends of a spur or branch so it leaves its
//! parent rail as a switch. Transcribed method for method from
//! `snapshots/src/Assembly-CSharp/RailJunction.cs`; managed code, so Mono narrows at stores only.
//!
//! Pure geometry: no RNG draw. A failed alignment restores the points it touched
//! ([`try_align_connection`], [`try_separate_entrances`]); a failed branch is discarded by its caller.

mod geometry;
#[cfg(test)]
mod tests;

use geometry::{crossing, get_side, has_sharp_turns, is_valid_junction, sample_path, shape_junction};

use crate::stagekit::path::PathInterpolator;
use crate::stages::rail::common::sign;
use crate::unity::Vec3;

/// `JunctionSteps`.
const STEPS: usize = 16;
/// `SampleCount`: `(JunctionSteps * 2 + 1) * JunctionSamplesPerStep + 1`.
const SAMPLES: usize = 265;
/// The entrance sample count, `(JunctionSteps + 2) * 8 + 1`.
const ENTRANCE_SAMPLES: usize = 145;

/// `TryAlignBranch` — both ends of a `GenerateRailBranching` branch onto its parent at
/// `start`/`end`. Mutates `path` whether or not it succeeds.
pub(crate) fn try_align_branch(
    path: &mut PathInterpolator,
    parent: &PathInterpolator,
    start: i32,
    end: i32,
    width: f32,
) -> bool {
    let last = path.points.len() - 1;
    if last <= 32 {
        return false;
    }
    path.points[0] = parent.points[start as usize];
    path.points[last] = parent.points[end as usize];
    let mut head = [Vec3::default(); SAMPLES];
    let mut tail = [Vec3::default(); SAMPLES];
    sample_path(parent, start - 1, 1, &mut head);
    sample_path(parent, end + 1, -1, &mut tail);
    let side = get_side(path.points[STEPS], &head);
    let side2 = get_side(path.points[last - STEPS], &tail);
    if side.abs() < width || side2.abs() < width || sign(side) == sign(side2) {
        return false;
    }
    let start_tangent = parent.tangents[start as usize];
    let end_tangent = -parent.tangents[end as usize];
    shape_junction(path, 0, 1, sign(side), start_tangent, &head, STEPS, width);
    shape_junction(path, last, -1, sign(side2), end_tangent, &tail, STEPS, width);
    path.recalculate_tangents();
    is_valid_junction(path, parent, 0, start, 1, 1, sign(side), &head, STEPS)
        && is_valid_junction(path, parent, last, end, -1, -1, sign(side2), &tail, STEPS)
}

/// `TryAlignConnection` — the last ≤16 points of a `GenerateRailLayout` spur onto its parent at
/// `attachment`, running `parent_direction` away from the spur. Restores them on failure.
pub(crate) fn try_align_connection(
    path: &mut PathInterpolator,
    parent: &PathInterpolator,
    attachment: i32,
    parent_direction: i32,
    width: f32,
) -> bool {
    let count = path.points.len();
    let last = count - 1;
    let mut steps = (STEPS as i32).min(count as i32 - 8);
    if !parent.circular {
        let room = if parent_direction > 0 {
            parent.points.len() as i32 - 1 - attachment
        } else {
            attachment
        };
        steps = steps.min(room - 2);
    }
    if steps < 8 || path.length <= 0.0 || parent.length <= 0.0 {
        return false;
    }
    let steps = steps as usize;
    let mut samples = [Vec3::default(); SAMPLES];
    let samples = &mut samples[..(steps * 2 + 1) * 8 + 1];
    sample_path(parent, attachment - parent_direction, parent_direction, samples);
    let side = get_side(path.points[last - steps], samples);
    if side.abs() < width {
        return false;
    }
    let saved: Vec<Vec3> = path.points[count - steps..].to_vec();
    path.points[last] = parent.points[attachment as usize];
    let parent_tangent = parent.tangents[attachment as usize] * parent_direction as f32;
    shape_junction(path, last, -1, sign(side), parent_tangent, samples, steps, width);
    path.recalculate_tangents();
    if is_valid_junction(path, parent, last, attachment, -1, parent_direction, sign(side), samples, steps) {
        return true;
    }
    path.points[count - steps..].copy_from_slice(&saved);
    path.recalculate_tangents();
    false
}

/// `TrySeparateEntrances` — the two spurs of a two-connector monument leave crossed; swap their
/// first points and pull the first 8, then 16, points across. Restores both on failure.
pub(crate) fn try_separate_entrances(
    first: &mut PathInterpolator,
    second: &mut PathInterpolator,
    first_forward: Vec3,
    second_forward: Vec3,
    width: f32,
    is_walkable: impl Fn(Vec3) -> bool,
) -> bool {
    if first.points.len() <= 33 || second.points.len() <= 33 {
        return false;
    }
    let offset = second.points[0] - first.points[0];
    let flat = offset.xz3d();
    if flat.magnitude() < width * 2.0
        || flat.magnitude() > width * 4.0
        || offset.y.abs() > 0.1
        || first_forward.angle(second_forward) > 1.0
        || flat.normalized().dot(first_forward.xz3d().normalized()).abs() > 0.1
    {
        return false;
    }
    if (first.points[STEPS] - second.points[STEPS]).dot(flat) <= 0.0 {
        return false;
    }
    let mut first_original = [Vec3::default(); ENTRANCE_SAMPLES];
    let mut second_original = [Vec3::default(); ENTRANCE_SAMPLES];
    sample_path(first, 0, 1, &mut first_original);
    sample_path(second, 0, 1, &mut second_original);
    if !crossing(&first_original, &second_original) {
        return false;
    }
    let first_saved: Vec<Vec3> = first.points[..STEPS].to_vec();
    let second_saved: Vec<Vec3> = second.points[..STEPS].to_vec();
    let mut first_samples = [Vec3::default(); ENTRANCE_SAMPLES];
    let mut second_samples = [Vec3::default(); ENTRANCE_SAMPLES];
    for reach in [8usize, 16] {
        for j in 0..reach {
            let t = ((j as f64 - 1.0) / (reach as f64 - 1.0)) as f32;
            let pull = (1.0 - crate::unity::smooth_step(0.0, 1.0, t) as f64) as f32;
            first.points[j] = first.points[j] + offset * pull;
            second.points[j] = second.points[j] - offset * pull;
        }
        first.points[0] = second_saved[0];
        second.points[0] = first_saved[0];
        first.recalculate_tangents();
        second.recalculate_tangents();
        sample_path(first, 0, 1, &mut first_samples);
        sample_path(second, 0, 1, &mut second_samples);
        if is_valid_entrance(first, second_forward, &first_original, &first_samples, &is_walkable)
            && is_valid_entrance(second, first_forward, &second_original, &second_samples, &is_walkable)
            && !crossing(&first_samples, &second_samples)
        {
            return true;
        }
        first.points[..STEPS].copy_from_slice(&first_saved);
        second.points[..STEPS].copy_from_slice(&second_saved);
    }
    first.recalculate_tangents();
    second.recalculate_tangents();
    false
}

/// `IsValidEntrance` — a sample may not newly leave walkable ground.
fn is_valid_entrance(
    path: &PathInterpolator,
    forward: Vec3,
    original: &[Vec3],
    samples: &[Vec3],
    is_walkable: &impl Fn(Vec3) -> bool,
) -> bool {
    if path.tangents[0].angle(forward) >= 8.0 || has_sharp_turns(path, 0, 1, STEPS) {
        return false;
    }
    samples.iter().zip(original).all(|(&now, &was)| is_walkable(now) || !is_walkable(was))
}
