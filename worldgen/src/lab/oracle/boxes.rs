//! Designed OBB pairs for the `MAPX_GJK_TRACE` oracle, and the scoring of the game's answers.
//!
//! Designed rather than recorded pairs: `GJK.Distance2` is a Burst direct call, so the shipped body is native and a pair recorded from a real stage exercises the whole
//! iteration at once — corners, support, three reductions and the tail — leaving a miss
//! unattributable. The groups below each leave one suspect.
//!
//! The record is the four `OBB` constructor arguments per box rather than a built OBB, so the port
//! and the game construct the box from identical inputs and the constructor is under test too.

use std::fs;
use std::path::Path;

use worldgen::formats::le;
use worldgen::oracle::bits::Same;
use worldgen::unity::gjk::{self, Bounds, Obb};
use worldgen::unity::quat::Quat;
use worldgen::math::ulp;
use worldgen::unity::{v3, Vec3};

mod designed;

pub use designed::designed_pairs;

/// - `axis` — identity rotation, integer positions and extents, well separated. Every corner sum
///   and every dot is exact, so a miss is structural: corner order, the support tie rule, or the
///   reduction picking a different feature. This group is the control.
/// - `ties` — `axis` with the boxes face-to-face on an axis, where whole faces project to the same
///   dot. Nothing but the strict `>` in `Support` decides which vertex wins, and the choice
///   propagates into the simplex.
/// - `rotated` — arbitrary Euler rotations and non-integer extents, still separated. The full walk
///   runs in dirty arithmetic; this is `axis` plus rounding.
/// - `grazing` — a separation of a few centimetres between 100 m boxes at world coordinates, so
///   the difference of the two supports is a catastrophic cancellation and the `1e-8` termination
///   test and the tetrahedron's `-1e-5` enclosure test are both live.
/// - `overlap` — interpenetrating, which must reach the enclosure path and return the literal 0.
/// - `monument` — the regime real callers land in: prefab-sized boxes, Y-only rotations, world
///   coordinates in the thousands.
/// - `witness` — the one pair a real stage (`PlaceMonuments` at order 17) caught the port on, and
///   its neighbourhood; `monument`'s random pairs never reproduced it. The first record is that
///   pair verbatim; the rest sweep the candidate around it, densely enough to cross whatever branch boundary it sits on.
///   A designed group is only as good as the case that motivated it — this is the case.
pub const GROUPS: [&str; 7] =
    ["axis", "ties", "rotated", "grazing", "overlap", "monument", "witness"];
const PER_GROUP: usize = 20_000;
const RECORD: usize = 128;

/// One box, as the four constructor arguments.
#[derive(Clone, Copy, Debug)]
pub struct Box3 {
    pub position: Vec3,
    pub scale: Vec3,
    pub rotation: Quat,
    pub bounds: Bounds,
}

impl Box3 {
    pub fn obb(self) -> Obb {
        Obb::new(self.position, self.scale, self.rotation, self.bounds)
    }
}

pub fn write_inputs(path: &Path) -> Result<usize, String> {
    let mut bytes = Vec::with_capacity(GROUPS.len() * PER_GROUP * RECORD);
    for (a, b) in designed_pairs() {
        for boxed in [a, b] {
            let (p, s, r, c, e) =
                (boxed.position, boxed.scale, boxed.rotation, boxed.bounds.center, boxed.bounds.extents);
            for value in [
                p.x, p.y, p.z, s.x, s.y, s.z, r.x, r.y, r.z, r.w, c.x, c.y, c.z, e.x, e.y, e.z,
            ] {
                bytes.extend_from_slice(&value.to_le_bytes());
            }
        }
    }

    fs::write(path, &bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(bytes.len() / RECORD)
}

fn read_pairs(path: &Path) -> Result<Vec<(Box3, Box3)>, String> {
    let raw = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let floats: Vec<f32> = le::values(&raw, f32::from_le_bytes).collect();
    Ok(floats
        .as_chunks::<{ RECORD / 4 }>()
        .0
        .iter()
        .map(|f| {
            let boxed = |at: usize| Box3 {
                position: v3(f[at], f[at + 1], f[at + 2]),
                scale: v3(f[at + 3], f[at + 4], f[at + 5]),
                rotation: worldgen::unity::quat::quat(f[at + 6], f[at + 7], f[at + 8], f[at + 9]),
                bounds: Bounds {
                    center: v3(f[at + 10], f[at + 11], f[at + 12]),
                    extents: v3(f[at + 13], f[at + 14], f[at + 15]),
                },
            };
            (boxed(0), boxed(16))
        })
        .collect())
}

/// Scores the port against the game's answers, per designed group. Returns the worst group's miss
/// count, which is the exit code the blame table reads.
pub fn score(inputs: &Path, answers: &Path) -> Result<usize, String> {
    let pairs = read_pairs(inputs)?;
    let truth = fs::read(answers).map_err(|e| format!("{}: {e}", answers.display()))?;
    let expected: Vec<f32> = le::values(&truth, f32::from_le_bytes).collect();
    if pairs.len() != expected.len() {
        return Err(format!("{} pairs but {} answers", pairs.len(), expected.len()));
    }

    let mut worst_group = 0usize;
    for (index, group) in GROUPS.iter().enumerate() {
        let span = index * PER_GROUP..((index + 1) * PER_GROUP).min(pairs.len());
        if span.is_empty() {
            continue;
        }
        let total = span.len();
        let mut exact = 0usize;
        let mut misses: Vec<usize> = Vec::new();
        for i in span {
            let (a, b) = pairs[i];
            if gjk::distance2(&a.obb(), &b.obb()).same(expected[i]) {
                exact += 1;
            } else {
                misses.push(i);
            }
        }
        println!(
            "  {group:<9} {exact:>6} / {total} ({:7.3}%)",
            exact as f64 * 100.0 / total as f64
        );
        blame(&pairs, &expected, &misses);
        worst_group = worst_group.max(total - exact);
    }
    Ok(worst_group)
}

/// Splits the misses by how far off they are and by which walk produced them.
///
/// One ulp with the same walk everywhere is rounding inside a reduction; a spread across decades,
/// or a walk that differs from the group's usual one, is a flipped branch — and the two are not
/// the same investigation. See docs/guides/BIT-EXACT-METHOD.md.
fn blame(pairs: &[(Box3, Box3)], expected: &[f32], misses: &[usize]) {
    if misses.is_empty() {
        return;
    }
    let (mut within_ulp, mut zero_disagreement) = (0usize, 0usize);
    let mut iterations = [0usize; 33];
    let mut enclosed = 0usize;
    for &i in misses {
        let (a, b) = pairs[i];
        let (ours, walk) = gjk::walk(&a.obb(), &b.obb());
        let want = expected[i];
        if (ours == 0.0) != (want == 0.0) {
            zero_disagreement += 1;
        } else if ulp::distance(ours, want) <= 1 {
            within_ulp += 1;
        }
        iterations[walk.iterations.min(32) as usize] += 1;
        enclosed += walk.enclosed as usize;
    }
    let share = |n: usize| n as f64 * 100.0 / misses.len() as f64;
    println!("    within 1 ulp                  {within_ulp:>7} ({:6.2}%)", share(within_ulp));
    println!(
        "    zero on one side only        {zero_disagreement:>7} ({:6.2}%)",
        share(zero_disagreement)
    );
    println!("    reached the enclosure path   {enclosed:>7} ({:6.2}%)", share(enclosed));
    let spread: Vec<String> = iterations
        .iter()
        .enumerate()
        .filter(|(_, &n)| n > 0)
        .map(|(i, n)| format!("{i}:{n}"))
        .collect();
    println!("    iterations                   {}", spread.join(" "));
}

#[cfg(test)]
mod tests;
