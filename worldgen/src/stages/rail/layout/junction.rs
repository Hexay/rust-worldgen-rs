use super::Spur;
use crate::stagekit::path::{PathInterpolator, PathList};
use crate::stagekit::monument::connects::{Connect, Monument};
use crate::stagekit::pathfinder::{PathFinder, Point};
use crate::stages::rail::common;
use crate::unity::{self, Vec3, UP};

/// The tail [`taper`] built, and where `RailJunction.TryAlignConnection` attaches the spur.
pub(super) struct Taper<'a> {
    pub(crate) points: Vec<Vec3>,
    /// `pathList2.Path`.
    pub(crate) parent: &'a PathInterpolator,
    /// `num7` — the parent node under the last tail point, wrapped or clamped.
    pub(crate) attachment: i32,
    /// `num8 = -b2`.
    pub(crate) direction: i32,
}

/// The eight points that curve the spur onto the rail it meets: pick the nearest node on that rail,
/// decide which way along it to run and which side to sit on, then step off with a `SmoothStep`
/// taper. `None` when there is no rail to join, which cannot happen on a world with a ring.
pub(super) fn taper<'a>(
    points: &[Vec3],
    outward: Vec3,
    rejoined: bool,
    prior: &'a [PathList],
    spurs: &'a [Spur],
    previous_side: &mut Option<i32>,
) -> Option<Taper<'a>> {
    let last = *points.last().expect("the caller checked the list is not empty");

    // A spur that reached the network joins one of the rails that were already there; one that only
    // reached an earlier spur joins that instead.
    let candidates: Vec<&PathList> = if rejoined {
        spurs.iter().map(|spur| &spur.list).collect()
    } else {
        prior.iter().collect()
    };
    let mut nearest = f32::MAX;
    let mut joined: Option<&'a PathList> = None;
    let mut at = -1i32;
    for rail in candidates {
        for (index, point) in rail.path.points.iter().enumerate() {
            let distance = last.distance(*point);
            if distance < nearest {
                nearest = distance;
                joined = Some(rail);
                at = index as i32;
            }
        }
    }
    let joined = joined?;

    let mut side = 1;
    if !rejoined {
        let tangent = joined.path.get_tangent_by_index(at);
        side = if tangent.angle(outward) < (-tangent).angle(outward) { 1 } else { -1 };
        match *previous_side {
            // `Swap(ref a2, ref b2); b2 = -b2` — the stored side becomes this spur's, and this spur
            // takes the negated stored one, so consecutive spurs off one monument alternate.
            Some(stored) => {
                *previous_side = Some(side);
                side = -stored;
            }
            None => *previous_side = Some(side),
        }
    }

    let along = common::normalize(
        joined.path.get_point_by_index(at + side * 8 * 2) - joined.path.get_point_by_index(at),
    );
    let mut across = crate::unity::quat::rot90().rotate(along);
    if !rejoined {
        let back = points[0.max(points.len() as i32 - 1 - 16) as usize];
        let heading = common::normalize(last - back);
        if -common::signed_angle(along, heading, UP) < 0.0 {
            across = -across;
        }
    }

    let tail = (0..8)
        .map(|i| {
            let t = unity::inverse_lerp(7.0, 0.0, i as f32);
            let offset = common::smooth_step(0.0, 2.0, t) * 4.0;
            joined.path.get_point_by_index(at + side * i) + across * offset
        })
        .collect();
    let count = joined.path.points.len() as i32;
    let attachment = at + side * 7;
    let attachment = if joined.path.circular {
        (attachment % count + count) % count
    } else {
        unity::clamp_int(attachment, 0, count - 1)
    };
    Some(Taper { points: tail, parent: &joined.path, attachment, direction: -side })
}

/// `GetComponentsInChildren<TerrainPathConnect>().Where(Type == Rail).OrderBy(DistanceToRail)`.
/// `OrderBy` is stable, so connectors equidistant from the network keep hierarchy order.
pub(super) fn rail_connects<'a>(monument: &'a Monument, prior: &[PathList]) -> Vec<&'a Connect> {
    let mut connects: Vec<&Connect> =
        monument.connects.iter().filter(|c| c.kind == "Rail").collect();
    connects.sort_by(|a, b| {
        distance_to_rail(a.position, prior)
            .partial_cmp(&distance_to_rail(b.position, prior))
            .expect("rail distances are finite")
    });
    connects
}

/// The local `DistanceToRail` — nearest node on any existing rail, measured in the plane.
fn distance_to_rail(world: Vec3, prior: &[PathList]) -> f32 {
    let mut nearest = f32::MAX;
    for rail in prior {
        for point in &rail.path.points {
            nearest = unity::min(nearest, (world - *point).magnitude_2d());
        }
    }
    nearest
}

/// The three cells one polyline step blocks: the cell itself and the two that close the L between
/// it and the previous cell. Returns the cell, to become the next step's previous.
pub(super) fn block(finder: &mut PathFinder, cell: Point, previous: Point) -> Point {
    finder.blocked_points_additional.insert(cell);
    finder.blocked_points_additional.insert(Point { x: cell.x, y: previous.y });
    finder.blocked_points_additional.insert(Point { x: previous.x, y: cell.y });
    cell
}
