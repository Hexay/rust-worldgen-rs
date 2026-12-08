//! `FindPairs` / `CoupleNeighbours`: rails whose beds overlap converge on one lift, so parallel
//! tracks are not left at different heights.

use super::clamp::bed_radius;
use super::{cap_at, evaluate, lift_at, RailLift};
use crate::unity::{clamp01, lerp, max, min, v2, Vec3};

/// `Pair`, with the two `RailLift` references held as indices into the lift list.
pub(super) struct Pair {
    a: usize,
    index_a: usize,
    b: usize,
    distance_b: f32,
}

pub(super) fn find_pairs(lifts: &[RailLift]) -> Vec<Pair> {
    let mut pairs = Vec::new();
    for (a, lift) in lifts.iter().enumerate() {
        for (b, other) in lifts.iter().enumerate() {
            if a == b {
                continue;
            }
            let reach = bed_radius(&lift.rail) + bed_radius(&other.rail);
            let r = reach as f64;
            let (lo_x, lo_z) = (other.min.x as f64 - r, other.min.y as f64 - r);
            let (hi_x, hi_z) = (other.max.x as f64 + r, other.max.y as f64 + r);
            if (lift.max.x as f64) < lo_x
                || (lift.min.x as f64) > hi_x
                || (lift.max.y as f64) < lo_z
                || (lift.min.y as f64) > hi_z
            {
                continue;
            }
            for (i, point) in lift.rail.path.points.iter().enumerate() {
                let (x, z) = (point.x as f64, point.z as f64);
                if !(x < lo_x) && !(x > hi_x) && !(z < lo_z) && !(z > hi_z) {
                    if let Some(distance_b) = try_get_nearest_distance(other, *point, reach) {
                        pairs.push(Pair { a, index_a: i, b, distance_b });
                    }
                }
            }
        }
    }
    pairs
}

pub(super) fn couple_neighbours(pairs: &[Pair], lifts: &mut [RailLift]) -> bool {
    let mut changed = vec![false; lifts.len()];
    for pair in pairs {
        let current_a = lifts[pair.a].lift[pair.index_a];
        let current_b = lift_at(&lifts[pair.b], pair.distance_b);
        if !(current_a <= 0.0) || !(current_b <= 0.0) {
            let distance = lifts[pair.a].distances[pair.index_a];
            let cap = min(cap_at(&lifts[pair.a], distance), cap_at(&lifts[pair.b], pair.distance_b));
            let target = min(max(current_a, current_b), cap);
            if move_towards(&mut lifts[pair.a], distance, current_a, target) {
                changed[pair.a] = true;
            }
            if move_towards(&mut lifts[pair.b], pair.distance_b, current_b, target) {
                changed[pair.b] = true;
            }
        }
    }
    // A HashSet in the C#; `Evaluate` reads only its own lift, so the order is immaterial.
    for (lift, _) in lifts.iter_mut().zip(&changed).filter(|(_, &c)| c) {
        evaluate(lift);
    }
    changed.contains(&true)
}

/// `TryGetNearestDistance` — `None` is `false`. The closing test compares the narrowed best
/// squared distance with the *wide* `maxDistance * maxDistance`, so a miss can still return `true`
/// when the f32 square rounded below the exact one.
pub(super) fn try_get_nearest_distance(lift: &RailLift, position: Vec3, max_distance: f32) -> Option<f32> {
    let points = &lift.rail.path.points;
    let mut best = max_distance * max_distance;
    let mut distance = 0.0f32;
    for i in 0..points.len() - 1 {
        let (from, to) = (points[i], points[i + 1]);
        let dx = to.x - from.x;
        let dz = to.z - from.z;
        let (wx, wz) = (dx as f64, dz as f64);
        let length2 = (wx * wx + wz * wz) as f32;
        let t = if length2 > 0.0 {
            let along = (position.x as f64 - from.x as f64) * wx + (position.z as f64 - from.z as f64) * wz;
            clamp01((along / length2 as f64) as f32)
        } else {
            0.0
        };
        let ox = (from.x as f64 + wx * t as f64 - position.x as f64) as f32;
        let oz = (from.z as f64 + wz * t as f64 - position.z as f64) as f32;
        let d2 = (ox as f64 * ox as f64 + oz as f64 * oz as f64) as f32;
        if !(d2 > best) {
            best = d2;
            distance = lerp(lift.distances[i], lift.distances[i + 1], t);
        }
    }
    ((best as f64) < max_distance as f64 * max_distance as f64).then_some(distance)
}

fn move_towards(lift: &mut RailLift, distance: f32, current: f32, target: f32) -> bool {
    let (current, wide_target, slack) = (current as f64, target as f64, 0.001f32 as f64);
    if current < wide_target - slack {
        lift.needs.push(v2(distance, target));
        return true;
    }
    if current > wide_target + slack {
        let capped = lift
            .caps
            .iter()
            .any(|cap| (cap.x - distance).abs() < 0.001 && (cap.y as f64) <= wide_target + slack);
        if capped {
            return false;
        }
        lift.caps.push(v2(distance, target));
        return true;
    }
    false
}
