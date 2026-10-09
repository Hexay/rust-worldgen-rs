//! The designed pair generators, one per group in [`GROUPS`].

use worldgen::unity::gjk::Bounds;
use worldgen::unity::quat::Quat;
use worldgen::unity::{v3, Vec3};

use super::{Box3, GROUPS, PER_GROUP};

/// The groups in [`GROUPS`] order, `PER_GROUP` pairs each — so a record's index names its group.
pub fn designed_pairs() -> Vec<(Box3, Box3)> {
    let mut pairs = Vec::with_capacity(GROUPS.len() * PER_GROUP);
    let mut rng = Rng(0x2545_F491);
    let unit = Vec3 { x: 1.0, y: 1.0, z: 1.0 };

    for group in 0..GROUPS.len() {
        for _ in 0..PER_GROUP {
            let (a, b) = match group {
                0 | 1 => {
                    let ea = rng.whole3(8.0, 2.0);
                    let eb = rng.whole3(8.0, 2.0);
                    let at = rng.whole3(20.0, 0.0);
                    let offset = if group == 0 {
                        let away = rng.whole3(30.0, 0.0);
                        v3(away.x + 40.0, away.y, away.z)
                    } else {
                        // Face to face along x, aligned on the other two axes: whole faces tie.
                        v3(ea.x + eb.x + rng.whole(4.0) + 2.0, 0.0, 0.0)
                    };
                    let boxed = |position: Vec3, extents: Vec3| Box3 {
                        position,
                        scale: unit,
                        rotation: worldgen::unity::quat::IDENTITY,
                        bounds: Bounds { center: Vec3::default(), extents },
                    };
                    (boxed(at, ea), boxed(at + offset, eb))
                }
                2 => {
                    let at = v3(rng.next() * 200.0, rng.next() * 40.0, rng.next() * 200.0);
                    let a = rotated_box(&mut rng, at);
                    let away = v3(
                        rng.next() * 300.0 + 120.0,
                        rng.next() * 40.0,
                        rng.next() * 300.0 + 120.0,
                    );
                    let b = rotated_box(&mut rng, a.position + away);
                    (a, b)
                }
                3 | 4 => {
                    let extents = v3(50.0 + rng.next() * 20.0, 20.0, 50.0 + rng.next() * 20.0);
                    let at = rng.spread3(-2000.0, 4000.0);
                    // Along x only, so the gap is a single subtraction of two large coordinates.
                    let gap =
                        if group == 3 { 0.01 + rng.next() * 0.5 } else { -(rng.next() * 20.0) };
                    let boxed = |position: Vec3| Box3 {
                        position,
                        scale: unit,
                        rotation: worldgen::unity::quat::IDENTITY,
                        bounds: Bounds { center: Vec3::default(), extents },
                    };
                    (boxed(at), boxed(at + v3(extents.x * 2.0 + gap, 0.0, 0.0)))
                }
                5 => (monument_box(&mut rng), monument_box(&mut rng)),
                _ => witness_pair(&mut rng, pairs.len() % PER_GROUP == 0),
            };
            pairs.push((a, b));
        }
    }
    pairs
}

/// The pair `PlaceMonuments` at order 17 caught, and its neighbourhood.
///
/// `a` is the placed `ue_jungle_swamp_a` landmark and `b` the `ue_lake_b` candidate, in that order —
/// `GetDistanceInfo` calls `placed.SqrDistance(candidate)` and `GJK.Distance2` is not
/// bit-symmetric, so swapping them tests a different function. Both boxes are given as the
/// constructor arguments that rebuild them: the landmark's dumped OBB has `bounds.center` zero and
/// unit scale, so the four-argument constructor reproduces it exactly.
///
/// `exact` yields the recorded pair untouched; otherwise the candidate is swept through a few
/// metres and a few degrees around it, which is where a branch boundary would have to lie.
fn witness_pair(rng: &mut Rng, exact: bool) -> (Box3, Box3) {
    let landmark = Box3 {
        position: v3(-406.2396, 11.0029545, 1524.403),
        scale: Vec3 { x: 1.0, y: 1.0, z: 1.0 },
        rotation: worldgen::unity::quat::quat(0.0, 0.9974317, 0.0, -0.07162398),
        bounds: Bounds { center: Vec3::default(), extents: v3(60.0, 20.0, 60.0) },
    };
    let candidate = Box3 {
        position: v3(-398.0877, 35.789608, 1013.3174),
        scale: Vec3 { x: 1.0, y: 1.0, z: 1.0 },
        rotation: worldgen::unity::quat::quat(0.0, -0.6507259, 0.0, 0.7593127),
        bounds: Bounds { center: v3(40.0, -20.0, -10.0), extents: v3(200.0, 40.0, 130.0) },
    };
    if exact {
        return (landmark, candidate);
    }

    let jitter = |rng: &mut Rng, span: f32| (rng.next() - 0.5) * span;
    let swept = Box3 {
        position: candidate.position
            + v3(jitter(rng, 8.0), jitter(rng, 4.0), jitter(rng, 8.0)),
        // Re-derived from an angle rather than perturbed component-wise: a quaternion nudged per
        // component is no longer unit, and Unity's rotate does not renormalise, so the sweep would
        // be testing denormalised rotations instead of nearby ones.
        rotation: Quat::euler(0.0, 278.5 + jitter(rng, 6.0), 0.0),
        ..candidate
    };
    (landmark, swept)
}

/// Arbitrary rotation, off-centre bounds and a non-unit scale — every term of the constructor and
/// of the corner sums is dirty.
fn rotated_box(rng: &mut Rng, at: Vec3) -> Box3 {
    Box3 {
        position: at,
        scale: rng.spread3(0.5, 1.0),
        rotation: Quat::euler(rng.next() * 360.0, rng.next() * 360.0, rng.next() * 360.0),
        bounds: Bounds { center: rng.spread3(-2.0, 4.0), extents: rng.spread3(1.0, 30.0) },
    }
}

/// A prefab-shaped box at world coordinates: `ue_jungle_swamp_a` is 120x40x120, and the corpus
/// runs from a few metres to ~400. Rotation is Y-only, which is all `ApplyDecorComponents` emits.
fn monument_box(rng: &mut Rng) -> Box3 {
    let span = 4.0 + rng.next() * rng.next() * 400.0;
    Box3 {
        position: v3(
            rng.next() * 4000.0 - 2000.0,
            rng.next() * 120.0,
            rng.next() * 4000.0 - 2000.0,
        ),
        scale: Vec3 { x: 1.0, y: 1.0, z: 1.0 },
        rotation: Quat::euler(0.0, rng.next() * 360.0, 0.0),
        bounds: Bounds::from_size(
            v3(0.0, rng.next() * 20.0, 0.0),
            v3(span, 10.0 + rng.next() * 60.0, span * (0.5 + rng.next())),
        ),
    }
}

/// xorshift32 — the inputs only have to be reproducible, not statistically good.
struct Rng(u32);

impl Rng {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as f32 / u32::MAX as f32
    }

    /// An even integer below `2 * span`. Integers to 2^24 and their halves are exact, so the
    /// `axis` and `ties` groups carry no rounding at all.
    fn whole(&mut self, span: f32) -> f32 {
        (self.next() * span).floor() * 2.0
    }

    fn whole3(&mut self, span: f32, offset: f32) -> Vec3 {
        v3(self.whole(span) + offset, self.whole(span) + offset, self.whole(span) + offset)
    }

    fn spread3(&mut self, low: f32, span: f32) -> Vec3 {
        v3(low + self.next() * span, low + self.next() * span, low + self.next() * span)
    }
}
