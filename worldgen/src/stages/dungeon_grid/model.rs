//! The stage's own data types — the connection hash, a path node, and a link chain's two sides.
//!
//! Kept apart from [`super::run`] so the entry point reads as the eight phases and nothing else.

use crate::stagekit::pathfinder::Point;
use crate::unity::quat::{Quat, IDENTITY};
use crate::unity::Vec3;
use crate::terrain::worldspacegrid::Grid;

use crate::stagekit::dungeon::grid_dump;
use super::ONE;

/// `DungeonGridConnectionHash`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Hash {
    pub(crate) north: bool,
    pub(crate) south: bool,
    pub(crate) west: bool,
    pub(crate) east: bool,
}

impl Hash {
    pub(crate) fn value(self) -> i32 {
        i32::from(self.north)
            | i32::from(self.south) << 1
            | i32::from(self.west) << 2
            | i32::from(self.east) << 3
    }
}

/// `PathNode` — a grid cell plus the monument it belongs to, by index into `landmarks.json`'s
/// monument list. `null` there is `None` here, and it is a broken input rather than a case.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Node {
    pub(crate) point: Point,
    pub(crate) monument: Option<usize>,
}

/// `PathLinkSegment`. The `link` is carried by value because the two origins are not link-folder
/// prefabs at all — one is the entrance's `DungeonGridLink`, the other the station's child.
#[derive(Clone, Copy, Debug)]
pub(crate) struct LinkSegment {
    pub(crate) position: Vec3,
    pub(crate) rotation: Quat,
    pub(crate) scale: Vec3,
    /// Index into the prefab table; `None` for an origin, which is never spawned.
    pub(crate) prefab: Option<usize>,
    pub(crate) link: grid_dump::GridLink,
}

#[derive(Clone, Debug)]
pub(crate) struct LinkSide {
    pub(crate) origin: LinkSegment,
    pub(crate) segments: Vec<LinkSegment>,
}

#[derive(Clone, Debug)]
pub(crate) struct Link {
    pub(crate) downwards: LinkSide,
    pub(crate) upwards: LinkSide,
}

impl Link {
    /// The two origins, built exactly as the C# does: the entrance's transform for `downwards`, the
    /// station's cell centre for `upwards`.
    ///
    /// `Quaternion.Euler(entrance.transform.rotation.eulerAngles)` is a **round trip through
    /// eulerAngles**, not a copy — [`crate::unity::quat::add_prefab_euler_round_trip`] is that exact pair,
    /// and it can move the entrance's `w`.
    pub(crate) fn new(
        entrance: &crate::stagekit::dungeon::runfile::Entrance,
        station: &grid_dump::Prefab,
        grid: Grid,
        x: i32,
        y: i32,
    ) -> Link {
        let station_link = station.link_child.expect("a station carries a DungeonGridLink child");
        Link {
            downwards: LinkSide {
                origin: LinkSegment {
                    position: entrance.position,
                    rotation: crate::unity::quat::add_prefab_euler_round_trip(entrance.rotation),
                    scale: ONE,
                    prefab: None,
                    link: entrance.link,
                },
                segments: Vec::new(),
            },
            upwards: LinkSide {
                origin: LinkSegment {
                    position: grid.grid_to_world(x, y),
                    rotation: Quat::euler(0.0, 0.0, 0.0),
                    scale: ONE,
                    prefab: None,
                    link: station_link,
                },
                segments: Vec::new(),
            },
        }
    }
}

/// `OrderByDescending(key)` — LINQ's sort is stable and its comparator is `Comparer<int>.Default`,
/// so ties keep their input order. Rust's `sort_by` on a reversed comparator would reverse them, and
/// the link array is scanned in this order by the priority watermark.
pub(crate) fn descending(items: &mut [usize], key: impl Fn(usize) -> i32) {
    let mut indexed: Vec<(i32, usize)> = items.iter().map(|&i| (key(i), i)).collect();
    indexed.sort_by_key(|e| std::cmp::Reverse(e.0));
    for (slot, (_, value)) in items.iter_mut().zip(indexed) {
        *slot = value;
    }
}

/// A `GridLink` for a prefab that has none. Never read: [`super::run`] rejects a link folder whose
/// entries are missing one, and nothing else indexes the table.
pub(crate) const PLACEHOLDER_LINK: grid_dump::GridLink = grid_dump::GridLink {
    up_type: grid_dump::LinkType::Default,
    down_type: grid_dump::LinkType::Default,
    priority: 0,
    rotation: 0,
    up: grid_dump::Socket { local_position: Vec3 { x: 0.0, y: 0.0, z: 0.0 }, local_rotation: IDENTITY },
    down: grid_dump::Socket { local_position: Vec3 { x: 0.0, y: 0.0, z: 0.0 }, local_rotation: IDENTITY },
};
