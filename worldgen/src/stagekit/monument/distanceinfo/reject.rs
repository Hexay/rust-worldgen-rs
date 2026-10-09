//! Proving `too_close_at` from the centres alone, before any box distance is computed.

use crate::unity::{self, Vec3};

use super::{Placed, Spawn};

/// The thresholds [`crate::stagekit::monument::score::too_close_at`] is about to apply.
///
/// Supplied to [`super::get_distance_info`] by a caller that will **discard the whole
/// `DistanceInfo` if they fire**, which is what makes the centre test below sound: it can prove the
/// reject without ever computing a value anything reads.
#[derive(Clone, Copy)]
pub(crate) struct Reject {
    pub(crate) same_type: f32,
    pub(crate) different_type: f32,
    pub(crate) dungeon_entrance: Option<f32>,
}

/// How close to a threshold the centre test declines to answer.
///
/// The bound is exact geometry — a box contains its own centre, so the distance between two boxes
/// is at most the distance between their centres — but the value it is standing in for is GJK's,
/// and GJK stops on a *relative* tolerance of 1e-8 (`gjk::walk`), i.e. ~1e-4 in the distance. A
/// candidate inside this band takes the exact path, so the margin costs a few unpruned pairs and
/// buys immunity to the one place the two could disagree.
const CENTRE_MARGIN: f32 = 0.99;

impl Reject {
    /// True when the centres alone prove `too_close_at` would fire, so no box distance is needed.
    ///
    /// Sound because `distance(A, B) <= |centre(A) - centre(B)|` for any two convex bodies that
    /// contain their own centres, and `sqrt` is monotone: a centre gap under the threshold puts the
    /// true minimum under it too. Rejecting is all the caller does with that fact.
    pub(super) fn proven_by_centres(
        &self,
        spawns: &[Spawn],
        placed: &Placed,
        folder: &str,
        centre: Vec3,
        dungeon_pos: Vec3,
    ) -> bool {
        let under = |gap2: f32, threshold: f32| {
            threshold > 0.0 && unity::sqrt(gap2) < threshold * CENTRE_MARGIN
        };
        for spawn in spawns {
            let gap2 = (spawn.obb.position - centre).sqr_magnitude();
            let threshold =
                if spawn.folder == folder { self.same_type } else { self.different_type };
            if under(gap2, threshold) {
                return true;
            }
        }
        for monument in &placed.monuments {
            if under((monument.position - centre).sqr_magnitude(), self.different_type) {
                return true;
            }
        }
        // Point-to-point, so no box bound is involved and no margin is needed — but it is left on
        // the same path because proving the reject here skips the same two GJK loops.
        if let Some(threshold) = self.dungeon_entrance {
            let entrances = placed
                .dungeon_entrances
                .iter()
                .copied()
                .chain(spawns.iter().filter(|s| s.dungeon_entrance).map(|s| s.dungeon_entrance_pos));
            for entrance in entrances {
                if under((entrance - dungeon_pos).sqr_magnitude(), threshold) {
                    return true;
                }
            }
        }
        false
    }
}
