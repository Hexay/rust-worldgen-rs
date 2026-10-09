//! `PlaceMonumentsRoadside.GetDistanceInfo`.
//!
//! A **different function** from `PlaceMonuments`', not a parameterisation of it. Three things
//! differ and each changes which sites survive:
//!
//! - Every `spawns` entry counts as **same type**. There is no `Folder` test at all, so two
//!   different roadside monuments space themselves against each other by `MinDistanceSameType`.
//! - `Path.Monuments` counts as *different* type only where
//!   `!prefab.HasDungeonLink || (!monument.HasDungeonLink && monument.WantsDungeonLink)`, and where
//!   the candidate **has** a dungeon link the complementary set counts as *same* type instead —
//!   together with every `DungeonGridEntrance`.
//! - There is no dungeon-entrance term. `PlaceMonuments` scores one; this stage's `DistanceInfo`
//!   has no such field and its reject test has no such clause.
//!
//! # Split in two, because one half never changes
//!
//! The stage measures the same candidate once per round, and only `spawns` — the round's own
//! placements — differs between those calls. [`roadside_fixed`] is everything read off
//! `Path.Monuments`, computed once per candidate; [`roadside_among`] folds a round's spawns in.
//!
//! The C# folds the same-type minimum spawns first and monuments after; this folds monuments
//! first. Exact all the same: both are `min` over one set of distances, and the prune only ever
//! skips a pair whose lower bound already clears the running minimum (see `get_distance_info`).

use crate::unity::gjk::{Bounds, Obb};
use crate::unity::quat::Quat;
use crate::unity::{self, Vec3};

use super::{sphere_gap, DistanceInfo, Placed, Spawn};

/// What one candidate's distances owe to `Path.Monuments` alone.
#[derive(Clone, Copy, Debug)]
pub(crate) struct RoadsideFixed {
    obb: Obb,
    /// The candidate box's bounding-sphere radius.
    radius: f32,
    /// Final: rooted, or the `f32::MAX` sentinel.
    min_different_type: f32,
    /// Still squared — the spawns have yet to be folded in.
    min_same_type: f32,
}

/// The caller must have checked [`Placed::links_complete`] first — `zip` would otherwise stop at the
/// shorter list and silently drop monuments from both sets, which relaxes the spacing and reads as a
/// stage that simply placed more. It is checked once per stage rather than per candidate because
/// `placed` cannot change within one.
pub(crate) fn roadside_fixed(
    placed: &Placed,
    bounds: Bounds,
    has_dungeon_link: bool,
    monument_pos: Vec3,
    monument_rot: Quat,
    monument_scale: Vec3,
) -> RoadsideFixed {
    debug_assert!(placed.links_complete());
    let obb = Obb::new(monument_pos, monument_scale, monument_rot, bounds);
    let radius = unity::sqrt(obb.reject);
    let monuments = || placed.monuments.iter().zip(&placed.links).zip(placed.radii());
    let nearest = |counts: &dyn Fn(&super::Link) -> bool| {
        let mut min = f32::MAX;
        for ((monument, link), monument_radius) in monuments() {
            if !counts(link) || sphere_gap(obb.position, radius, monument.position, *monument_radius) >= min {
                continue;
            }
            min = min.min(monument.sqr_distance(&obb));
        }
        min
    };

    let min_different_type = nearest(&|link| !has_dungeon_link || (!link.has && link.wants));
    let mut min_same_type = f32::MAX;
    if has_dungeon_link {
        min_same_type = nearest(&|link| link.has || !link.wants);
        for entrance in &placed.dungeon_entrances {
            min_same_type = min_same_type.min((*entrance - monument_pos).sqr_magnitude());
        }
    }
    RoadsideFixed { obb, radius, min_different_type: root(min_different_type), min_same_type }
}

/// `GetDistanceInfo` for the candidate `fixed` was measured for, among this round's `spawns`.
pub(crate) fn roadside_among(spawns: &[Spawn], fixed: &RoadsideFixed) -> DistanceInfo {
    let mut min_same_type = fixed.min_same_type;
    for spawn in spawns {
        if sphere_gap(fixed.obb.position, fixed.radius, spawn.obb.position, spawn.radius) >= min_same_type {
            continue;
        }
        min_same_type = min_same_type.min(spawn.obb.sqr_distance(&fixed.obb));
    }
    DistanceInfo {
        min_same_type: root(min_same_type),
        min_different_type: fixed.min_different_type,
        ..DistanceInfo::default()
    }
}

/// The sentinel survives on exact `!=` — see `get_distance_info`.
fn root(value: f32) -> f32 {
    if value != f32::MAX {
        unity::sqrt(value)
    } else {
        value
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stagekit::monument::distanceinfo::Link;
    use crate::unity::v3;

    fn bounds() -> Bounds {
        Bounds::from_size(v3(0.0, 0.0, 0.0), v3(20.0, 10.0, 30.0))
    }

    fn turned(degrees: f32) -> Quat {
        Quat::euler(0.0, degrees, 0.0)
    }

    /// `GetDistanceInfo` as the C# writes it: one pass, every pair measured, spawns before monuments.
    fn unsplit(spawns: &[Spawn], placed: &Placed, link: bool, pos: Vec3, rot: Quat) -> DistanceInfo {
        let obb = Obb::new(pos, v3(1.0, 1.0, 1.0), rot, bounds());
        let mut info = DistanceInfo::default();
        for (monument, flags) in placed.monuments.iter().zip(&placed.links) {
            if !link || (!flags.has && flags.wants) {
                info.min_different_type = info.min_different_type.min(monument.sqr_distance(&obb));
            }
        }
        for spawn in spawns {
            info.min_same_type = info.min_same_type.min(spawn.obb.sqr_distance(&obb));
        }
        if link {
            for (monument, flags) in placed.monuments.iter().zip(&placed.links) {
                if flags.has || !flags.wants {
                    info.min_same_type = info.min_same_type.min(monument.sqr_distance(&obb));
                }
            }
            for entrance in &placed.dungeon_entrances {
                info.min_same_type = info.min_same_type.min((*entrance - pos).sqr_magnitude());
            }
        }
        info.min_same_type = root(info.min_same_type);
        info.min_different_type = root(info.min_different_type);
        info
    }

    /// Bit-for-bit, with and without a dungeon link, near and far, and with no spawns at all.
    #[test]
    fn the_split_measure_is_the_single_pass() {
        let monument = |x: f32, z: f32, yaw: f32| Obb::unscaled(v3(x, 3.0, z), turned(yaw), bounds());
        let placed = Placed {
            monuments: vec![monument(120.0, -40.0, 17.0), monument(-310.0, 95.0, 123.0), monument(15.0, 600.0, 251.0)],
            links: vec![
                Link { has: true, wants: false },
                Link { has: false, wants: true },
                Link { has: false, wants: false },
            ],
            dungeon_entrances: vec![v3(-77.0, 0.0, 41.0), v3(900.0, 0.0, -900.0)],
            ..Placed::default()
        };
        let spawn = |x: f32, z: f32, yaw: f32| {
            Spawn::new(String::new(), v3(x, 5.0, z), turned(yaw), v3(1.0, 1.0, 1.0), bounds(), None)
        };
        let rounds = [vec![], vec![spawn(60.0, 60.0, 33.0)], vec![spawn(-500.0, 2.0, 301.0), spawn(44.0, -19.0, 77.0)]];

        let mut compared = 0;
        for link in [false, true] {
            for step in 0..40 {
                let pos = v3(-400.0 + 23.7 * step as f32, 4.0, 310.0 - 17.3 * step as f32);
                let rot = turned(9.1 * step as f32);
                let fixed = roadside_fixed(&placed, bounds(), link, pos, rot, v3(1.0, 1.0, 1.0));
                for spawns in &rounds {
                    let (ours, theirs) = (roadside_among(spawns, &fixed), unsplit(spawns, &placed, link, pos, rot));
                    assert_eq!(ours.min_same_type.to_bits(), theirs.min_same_type.to_bits(), "same, link {link} step {step}");
                    assert_eq!(
                        ours.min_different_type.to_bits(),
                        theirs.min_different_type.to_bits(),
                        "different, link {link} step {step}"
                    );
                    compared += 1;
                }
            }
        }
        assert_eq!(compared, 240);
    }
}
