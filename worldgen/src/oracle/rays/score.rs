//! The port against the raycast oracle's answers, per group, plus the ray-end accept rule read off
//! the `end` sweep.

use std::path::Path;

use super::{group, ours, physx_scales, read, GROUPS};
use crate::math::ulp;

#[derive(Default, Debug, Clone, Copy)]
pub struct Tally {
    pub(crate) casts: usize,
    /// Hit on one side only.
    pub hit_miss: usize,
    pub(crate) both: usize,
    pub distance_off: usize,
    pub point_off: usize,
    pub(crate) triangle_off: usize,
    pub(crate) worst_distance_ulps: u32,
}

/// The accept rules a ray-end cast can be scored against, as `(name, accept(t, reach))`. The port
/// must cast past the end for these to be judged, so `score` asks it for the hit at `UNBOUNDED`.
const UNBOUNDED: f32 = 8192.0;
type Rule = (&'static str, fn(f32, f32) -> bool);
const RULES: [Rule; 4] = [
    ("t <= reach + 1e-3", |t, r| t <= r + 1e-3),
    ("t <  reach + 1e-3", |t, r| t < r + 1e-3),
    ("t <= reach", |t, r| t <= r),
    ("t <  reach", |t, r| t < r),
];

/// Per-group tallies, and per rule how many `end` casts it decides the game's way, split
/// `[identity scale, scaled]`.
pub fn score(input: &Path, answers: &Path) -> Result<(Vec<Tally>, Vec<[usize; 2]>), String> {
    let (meshes, casts, answers) = read(input, answers)?;
    let scales = physx_scales(meshes.len(), &casts, &answers);
    let mut tallies = vec![Tally::default(); GROUPS.len()];
    let mut rules = vec![[0usize; 2]; RULES.len()];
    let mut end_casts = [0usize; 2];
    for ((cast, answer), &scale) in casts.iter().zip(&answers).zip(&scales) {
        let g = group(cast);
        let mesh = &meshes[cast.mesh as usize];
        let tally = &mut tallies[g];
        tally.casts += 1;
        match (ours(mesh, cast, answer, scale, cast.max), answer.hit) {
            (Some(h), Some((distance, point, triangle))) => {
                tally.both += 1;
                if h.distance.to_bits() != distance.to_bits() {
                    tally.distance_off += 1;
                    tally.worst_distance_ulps = tally.worst_distance_ulps.max(ulp::distance(h.distance, distance));
                }
                let bits = |v: crate::unity::Vec3| [v.x.to_bits(), v.y.to_bits(), v.z.to_bits()];
                tally.point_off += usize::from(bits(h.point) != bits(point));
                tally.triangle_off += usize::from(h.triangle as i32 != triangle);
            }
            (None, None) => {}
            _ => tally.hit_miss += 1,
        }
        if g == 0 {
            let path = usize::from(scale != crate::unity::v3(1.0, 1.0, 1.0));
            end_casts[path] += 1;
            let unbounded = ours(mesh, cast, answer, scale, UNBOUNDED);
            // A power of two scales exactly, so this recovers `max * magnitude` bit for bit.
            let reach = unbounded.map_or(0.0, |h| h.reach / UNBOUNDED * cast.max);
            for (count, (_, rule)) in rules.iter_mut().zip(RULES) {
                let predicted = unbounded.is_some_and(|h| rule(h.local, reach));
                count[path] += usize::from(predicted == answer.hit.is_some());
            }
        }
    }
    for (name, t) in GROUPS.iter().zip(&tallies) {
        println!(
            "  {name:<10} casts {:>6}  hit/miss {:>5}  both {:>6}  distance off {:>5} (worst {} ulps)  point off {:>5}  triangle off {:>4}",
            t.casts, t.hit_miss, t.both, t.distance_off, t.worst_distance_ulps, t.point_off, t.triangle_off
        );
    }
    println!("  ray-end rules over {} identity-scale / {} scaled `end` casts:", end_casts[0], end_casts[1]);
    for ((name, _), count) in RULES.iter().zip(&rules) {
        println!("    {name:<20} {:>6} {:>6}", count[0], count[1]);
    }
    Ok((tallies, rules))
}
