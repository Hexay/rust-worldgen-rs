//! `PlaceMonumentsRoadside`'s candidate generation — the half that differs from `PlaceMonuments`.
//!
//! The two stages share everything from the distance gates onward. What differs is where the
//! candidates come from: `PlaceMonuments` draws `Attempts` random positions, and this walks each
//! eligible road spline in 5 m steps and emits **two** candidates per step, one facing each way.
//!
//! <!-- spec: Assembly-CSharp/PlaceMonumentsRoadside#Process -->
//! ```csharp
//! foreach (PathList road in TerrainMeta.Path.Roads) {
//!     bool flag = ...;                       // RoadMode -> which Hierarchy values qualify
//!     if (!flag) continue;
//!     PathInterpolator path = road.Path;
//!     float num4 = 5f, num5 = 5f;
//!     float num6 = path.StartOffset + num5 + num3;
//!     float num7 = path.Length - path.EndOffset - num5 - num3;
//!     for (float num8 = num6; num8 <= num7; num8 += num4) {
//!         float distance = num8 - num3, distance2 = num8 + num3;
//!         int prevIndex = path.GetPrevIndex(distance);
//!         int nextIndex = path.GetNextIndex(distance2);
//!         Vector3 point = path.GetPoint(prevIndex), point2 = path.GetPoint(nextIndex);
//!         Vector3 vector2 = (point + point2) * 0.5f;
//!         Vector3 normalized = (point2 - point).normalized;
//!         for (int n = -1; n <= 1; n += 2) {
//!             Quaternion quaternion = Quaternion.LookRotation(n * normalized.XZ3D());
//!             Vector3 position = vector2;
//!             Quaternion quaternion2 = quaternion * Quaternion.LookRotation(zero2);
//!             position -= quaternion2 * zero;
//!             ... candidates.Add(...)
//!         }
//!     }
//! }
//! ```
//!
//! # `zero`, `zero2` and `num3` come from the prefab's road connectors
//!
//! Before the road walk, the stage reads every `TerrainPathConnect` of type `Road` in the prefab —
//! `GetComponentsInChildren<TerrainPathConnect>(includeInactive: true)`, so an inactive one counts —
//! and reduces them to three numbers:
//!
//! - `zero` — the mean of their XZ positions, the monument's road-facing centroid. The candidate
//!   position is the spline midpoint **minus** this, rotated, so the connector lands on the road.
//! - `zero2` — the FIRST connector minus the SECOND, normalised. Only indices 0 and 1 contribute,
//!   whatever the count, and it is the axis the monument is turned to lie along.
//! - `num3` — the mean of their magnitudes, which sets how far along the spline the two sample
//!   points are taken and how far from each end the walk starts.
//!
//! `zero` and `num3` are divided by the count **only when there is more than one connector**
//! (`if (num2 > 1)`), so a single-connector prefab keeps the raw sum — which for one term is the
//! same number. A prefab with **zero** road connectors divides by nothing and keeps
//! `zero = (0,0,0)`, `num3 = 0`: it still generates candidates, centred on the spline.

#[cfg(test)]
mod tests;
mod select;
mod stream;

pub(crate) use select::{place, Group};
#[cfg(test)]
pub(crate) use select::Outcome;

use crate::unity::lookrotation::look_rotation;
use crate::stagekit::path::PathInterpolator;
use crate::unity::quat::Quat;
use crate::unity::{v3, Vec3};

/// `PlaceMonumentsRoadside.RoadMode` — which `Hierarchy` values a road must have to qualify.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum RoadMode {
    SideRoadOrRingRoad,
    SideRoad,
    RingRoad,
    SideRoadOrDesireTrail,
    DesireTrail,
}

impl RoadMode {
    /// The serialized enum is an int, and the order is the declaration order.
    pub(crate) fn from_value(value: i64) -> RoadMode {
        match value {
            1 => RoadMode::SideRoad,
            2 => RoadMode::RingRoad,
            3 => RoadMode::SideRoadOrDesireTrail,
            4 => RoadMode::DesireTrail,
            _ => RoadMode::SideRoadOrRingRoad,
        }
    }

    /// `RoadType` as the stage dump writes it, which is the enum **name** — `"SideRoadOrRingRoad"`
    /// at order 73 — not the int [`Self::from_value`] takes. An unknown name is refused rather than
    /// defaulted: every mode names a different set of roads, so guessing silently walks the wrong
    /// splines and the stage still reports a plausible count.
    pub(crate) fn from_field(value: Option<&crate::formats::json::Value>) -> Result<RoadMode, String> {
        match value.and_then(crate::formats::json::Value::string) {
            Some("SideRoadOrRingRoad") => Ok(RoadMode::SideRoadOrRingRoad),
            Some("SideRoad") => Ok(RoadMode::SideRoad),
            Some("RingRoad") => Ok(RoadMode::RingRoad),
            Some("SideRoadOrDesireTrail") => Ok(RoadMode::SideRoadOrDesireTrail),
            Some("DesireTrail") => Ok(RoadMode::DesireTrail),
            Some(text) => match text.trim().parse::<i64>() {
                Ok(value) => Ok(RoadMode::from_value(value)),
                Err(_) => Err(format!("RoadType {text:?} is not a RoadMode")),
            },
            None => Err("the stage record has no RoadType".to_string()),
        }
    }

    pub(crate) fn accepts(self, hierarchy: i32) -> bool {
        match self {
            RoadMode::SideRoadOrRingRoad => hierarchy == 0 || hierarchy == 1,
            RoadMode::SideRoad => hierarchy == 1,
            RoadMode::RingRoad => hierarchy == 0,
            RoadMode::SideRoadOrDesireTrail => hierarchy == 1 || hierarchy == 2,
            RoadMode::DesireTrail => hierarchy == 2,
        }
    }
}

/// The three numbers the prefab's `Road` connectors reduce to — see this module's header.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Connectors {
    /// `zero` — the mean XZ position.
    pub(crate) centroid: Vec3,
    /// `zero2` — first minus second, normalised.
    pub(crate) axis: Vec3,
    /// `num3` — the mean magnitude.
    pub(crate) reach: f32,
}

/// `zero`, `zero2` and `num3`, from the world positions of the prefab's `Road` connectors.
///
/// `positions` are `terrainPathConnect.transform.position`, in the order
/// `GetComponentsInChildren` returns them — which `prefabbake --write-connects` preserves, and which
/// matters because only the first two decide `axis`.
pub(crate) fn connectors(positions: &[Vec3]) -> Connectors {
    let mut centroid = v3(0.0, 0.0, 0.0);
    let mut axis = v3(0.0, 0.0, 0.0);
    let mut reach = 0.0f32;
    let mut count = 0i32;
    for position in positions {
        let flat = position.xz3d();
        centroid = centroid + flat;
        reach += flat.magnitude();
        // Indices 0 and 1 only, and the second SUBTRACTS — `zero2` is a difference, not a sum.
        if count == 0 {
            axis = axis + flat;
        }
        if count == 1 {
            axis = axis - flat;
        }
        count += 1;
    }
    let axis = axis.normalized();
    // `if (num2 > 1)` — a single connector keeps the raw sum, which for one term is the same value,
    // and zero connectors keep `(0,0,0)` and `0`. Transcribed as the guard rather than as an
    // unconditional divide, which would be a division by zero in the empty case.
    if count > 1 {
        centroid = v3(centroid.x / count as f32, centroid.y / count as f32, centroid.z / count as f32);
        reach /= count as f32;
    }
    Connectors { centroid, axis, reach }
}

/// One candidate site: where the monument would go, and which spline nodes it would straighten.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Candidate {
    pub(crate) position: Vec3,
    pub(crate) rotation: Quat,
    /// Which road produced this, as an index into the caller's `Roads` list. `SpawnInfo` carries the
    /// `PathInterpolator` itself; an index is the same identity here and keeps the candidate `Copy`.
    /// Without it the straighten cannot be applied — the winner knows its node span but not whose.
    pub(crate) road: usize,
    pub(crate) path_start_index: i32,
    pub(crate) path_end_index: i32,
}

/// Every candidate one road contributes, in the order `Process` appends them.
///
/// The order is the shuffle's input, so it is part of the RNG stream — a port that emitted the two
/// facings in the other order, or walked the roads in another sequence, would draw a different
/// permutation from the same seed.
pub(crate) fn candidates(
    road: usize,
    path: &PathInterpolator,
    connectors: Connectors,
    out: &mut Vec<Candidate>,
) {
    let step = 5.0f32;
    let margin = 5.0f32;
    let from = path.start_offset() + margin + connectors.reach;
    let to = path.length - path.end_offset() - margin - connectors.reach;

    // `for (float num8 = num6; num8 <= num7; num8 += num4)` — a float accumulator, so the step count
    // is whatever repeated addition gives and not `(to - from) / step`. Kept literal: the two differ
    // once rounding makes the accumulator land a hair either side of `to`.
    let mut at = from;
    while at <= to {
        let prev_index = get_prev_index(path, at - connectors.reach);
        let next_index = get_next_index(path, at + connectors.reach);
        let a = path.get_point_index(prev_index);
        let b = path.get_point_index(next_index);
        let midpoint = (a + b) * 0.5;
        let along = (b - a).normalized();

        // `for (int n = -1; n <= 1; n += 2)` — exactly -1 then +1, both facings of the same site.
        for sign in [-1.0f32, 1.0] {
            let facing = look_rotation((along * sign).xz3d(),v3(0.0, 1.0, 0.0));
            // `quaternion2 *= Quaternion.LookRotation(zero2)` — the facing on the LEFT, so the
            // connector axis is applied in the road's frame rather than the world's.
            let rotation = facing.mul(look_rotation(connectors.axis, v3(0.0, 1.0, 0.0)));
            let position = midpoint - rotation.rotate(connectors.centroid);
            out.push(Candidate {
                position,
                rotation,
                road,
                path_start_index: prev_index,
                path_end_index: next_index,
            });
        }
        at += step;
    }
}

/// `PathInterpolator.GetPrevIndex` — `FloorToInt(distance / Length * (Points.Length - 1))`.
fn get_prev_index(path: &PathInterpolator, distance: f32) -> i32 {
    index_scale(path, distance).floor() as i32
}

/// `PathInterpolator.GetNextIndex` — the same with `CeilToInt`.
fn get_next_index(path: &PathInterpolator, distance: f32) -> i32 {
    index_scale(path, distance).ceil() as i32
}

/// Mono evaluates the quotient and product in double and narrows once, at `FloorToInt`'s float
/// parameter; two f32 roundings move candidates to the next node.
fn index_scale(path: &PathInterpolator, distance: f32) -> f32 {
    (f64::from(distance) / f64::from(path.length) * f64::from((path.points.len() as i32 - 1) as f32)) as f32
}

/// `PathInterpolator.Straighten` — replace the interior nodes between two indices with a straight
/// lerp, and slerp their tangents to match.
///
/// Run after the winning set is placed, on each chosen path, and followed by `RecalculateLength`.
/// It mutates the road the `.map` then serialises, so it is not cosmetic: a monument placed on a
/// bend flattens that bend.
pub(crate) fn straighten(path: &mut PathInterpolator, start: i32, end: i32, model: crate::unity::slerp::Model) {
    if end <= start || start < 0 || end as usize >= path.points.len() {
        return;
    }
    let (a, b) = (path.points[start as usize], path.points[end as usize]);
    let (ta, tb) = (path.tangents[start as usize], path.tangents[end as usize]);
    let inverse = 1.0 / (end - start) as f32;
    for i in (start + 1)..=(end - 1) {
        let t = (i - start) as f32 * inverse;
        path.points[i as usize] = a.lerp(b, t);
        path.tangents[i as usize] = model.slerp(ta, tb, t);
    }
}
