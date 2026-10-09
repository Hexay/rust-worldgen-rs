//! The six read-only tests the placement asks about a candidate pose. None draws randomness.
//!
//! Every one of them iterates `segments`, including segments whose link is null (transitions), and
//! every one of them is null-tolerant for that reason — the C# either null-checks explicitly
//! (`NeighbourMatches`, `CountLocal`) or is only ever reached before any transition exists.

use super::{base_dump, Segment, World, EXTRUDE_NEGATIVE, EXTRUDE_POSITIVE, ONE};
use crate::unity::obb;
use crate::unity::gjk::{Bounds, Obb};
use crate::unity::quat::Quat;
use crate::terrain::sample;
use crate::unity::Vec3;

/// `NeighbourMatches`. The `link == null` branch **resets both flags** rather than skipping, so a
/// transition already sitting on this socket disqualifies a second one — and only if it is seen
/// after the two matches, since a later reset wipes them.
pub(super) fn neighbour_matches(
    world: &World,
    segments: &[Segment],
    transition: &base_dump::Transition,
    at: Vec3,
) -> bool {
    let mut first = false;
    let mut second = false;
    for segment in segments {
        let Some(link) = world.link(segment) else {
            if (segment.position - at).sqr_magnitude() < 0.01 {
                first = false;
                second = false;
            }
            continue;
        };
        for socket in &link.sockets {
            let world_position = segment.position + segment.rotation.rotate(socket.local_position);
            if (world_position - at).sqr_magnitude() < 0.01 {
                if !first && link.kind == transition.neighbour1 {
                    first = true;
                } else if !second && link.kind == transition.neighbour2 {
                    second = true;
                }
            }
        }
    }
    first && second
}

/// `IsFullyOccupied` — every one of this segment's sockets already has a partner.
pub(super) fn is_fully_occupied(world: &World, segments: &[Segment], index: usize) -> bool {
    let segment = segments[index];
    let Some(link) = world.link(&segment) else { return false };
    socket_matches(world, segments, link, segment.position, segment.rotation)
        == link.sockets.len() as i32
}

/// `SocketMatches` — how many of `link`'s sockets coincide with a socket already in `segments`.
///
/// The `socket == socket2` skip is **component** identity, so two segments placed from one prefab
/// never match each other. See hazard 1 in [`super`].
pub(super) fn socket_matches(
    world: &World,
    segments: &[Segment],
    link: &base_dump::Link,
    position: Vec3,
    rotation: Quat,
) -> i32 {
    let mut count = 0;
    for segment in segments {
        let Some(other) = world.link(segment) else { continue };
        for socket in &other.sockets {
            let a = segment.position + segment.rotation.rotate(socket.local_position);
            for candidate in &link.sockets {
                if socket.id == candidate.id {
                    continue;
                }
                let b = position + rotation.rotate(candidate.local_position);
                if (a - b).sqr_magnitude() < 0.01 {
                    count += 1;
                }
            }
        }
    }
    count
}

pub(super) fn is_occupied(
    world: &World,
    segments: &[Segment],
    socket: (i64, usize),
    at: Vec3,
) -> bool {
    segments.iter().any(|segment| {
        world.link(segment).is_some_and(|link| {
            link.sockets.iter().any(|other| {
                other.id != socket
                    && (segment.position + segment.rotation.rotate(other.local_position) - at)
                        .sqr_magnitude()
                        < 0.01
            })
        })
    })
}

/// `CountLocal` — the same link, or any link sharing a non-negative `MaxCountIdentifier`.
pub(super) fn count_local(world: &World, segments: &[Segment], link: &base_dump::Link) -> i32 {
    segments
        .iter()
        .filter_map(|s| world.link(s))
        .filter(|other| {
            other.id == link.id
                || (other.max_count_identifier >= 0
                    && other.max_count_identifier == link.max_count_identifier)
        })
        .count() as i32
}

/// `CountGlobal` — the same walk over this dungeon's list *and* over every dungeon placed so far.
pub(super) fn count_global(
    world: &World,
    segments: &[Segment],
    total: &[Segment],
    link: &base_dump::Link,
) -> i32 {
    count_local(world, segments, link) + count_local(world, total, link)
}

/// `IsBlocked` — two sweeps, not one. The first tests the candidate's volumes against every placed
/// volume and against every placed socket; the second tests every placed volume against the
/// candidate's sockets. A socket inside a volume is allowed only when it coincides with a socket of
/// the box's owner, which is what lets two pieces share a doorway.
///
/// The asymmetry in the extrusions is deliberate in the C# and load-bearing: volume-versus-volume
/// uses the **shrunk** boxes on both sides (so touching faces do not collide), socket-versus-volume
/// the **grown** one (so a socket exactly on a face counts as inside).
pub(super) fn is_blocked(
    world: &World,
    segments: &[Segment],
    link: &base_dump::Link,
    position: Vec3,
    rotation: Quat,
) -> bool {
    for volume in &link.volumes {
        let shrunk = volume_bounds(volume, position, rotation, EXTRUDE_NEGATIVE);
        let grown = volume_bounds(volume, position, rotation, EXTRUDE_POSITIVE);
        for segment in segments {
            let Some(other) = world.link(segment) else { continue };
            for placed in &other.volumes {
                let box_ =
                    volume_bounds(placed, segment.position, segment.rotation, EXTRUDE_NEGATIVE);
                if obb::intersects(&shrunk, &box_) {
                    return true;
                }
            }
            for socket in &other.sockets {
                let at = segment.position + segment.rotation.rotate(socket.local_position);
                if !obb::contains(&grown, at) {
                    continue;
                }
                let shared = link.sockets.iter().any(|candidate| {
                    (at - (position + rotation.rotate(candidate.local_position))).sqr_magnitude()
                        < 0.01
                });
                if !shared {
                    return true;
                }
            }
        }
    }

    for segment in segments {
        let Some(other) = world.link(segment) else { continue };
        for placed in &other.volumes {
            let grown = volume_bounds(placed, segment.position, segment.rotation, EXTRUDE_POSITIVE);
            for candidate in &link.sockets {
                let at = position + rotation.rotate(candidate.local_position);
                if !obb::contains(&grown, at) {
                    continue;
                }
                let shared = other.sockets.iter().any(|socket| {
                    (segment.position + segment.rotation.rotate(socket.local_position) - at)
                        .sqr_magnitude()
                        < 0.01
                });
                if !shared {
                    return true;
                }
            }
        }
    }
    false
}

/// `DungeonVolume.GetBounds(position, rotation, extrude)`. Note the third `OBB` constructor: the
/// position is taken verbatim and the *size* is halved, so the bounds centre is folded into the
/// position rather than into the box.
fn volume_bounds(volume: &base_dump::Volume, position: Vec3, rotation: Quat, extrude: Vec3) -> Obb {
    let offset = volume.local_rotation.rotate(volume.center) + volume.local_position;
    obb::obb_from_size(
        position + rotation.rotate(offset),
        volume.size + extrude,
        rotation.mul(volume.local_rotation),
    )
}

/// `Prefab.CheckEnvironmentVolumesOutsideTerrain(pos, rot, one, UnderwaterLab, 0, 1f)`.
///
/// **Not** a PhysX query, which is what makes the stage portable at all. It reads
/// only the prefab's own `EnvironmentVolume` components and the height map, unlike the plain
/// `CheckEnvironmentVolumes` that `GenerateDungeonGrid` gates on, which bottoms out in
/// `EnvironmentManager.Check` → `Physics.OverlapBoxNonAlloc` against the live scene.
///
/// `OBB.Transform` leaves the axes stale and `GetPoint`/`ToBounds` read them — see
/// [`obb::transform`]. The four corners go to the rasteriser in the C#'s own order, which is
/// winding-sensitive.
pub(super) fn check_outside_terrain(
    world: &World,
    prefab: &base_dump::Prefab,
    position: Vec3,
    rotation: Quat,
) -> bool {
    if prefab.env_volumes.is_empty() {
        return true;
    }
    let terrain = world.sampler.terrain;
    for volume in &prefab.env_volumes {
        // typeRequire = UnderwaterLab, typeIgnore = 0 — the ignore clause can never fire.
        if volume.kind & base_dump::UNDERWATER_LAB == 0 {
            continue;
        }
        let local = Obb::new(
            volume.position,
            volume.lossy_scale,
            volume.rotation,
            Bounds::from_size(volume.center, volume.size),
        );
        let obb = obb::transform(&local, position, ONE, rotation);
        let min = obb::to_bounds(&obb).0.y - 1.0;

        let mut fail = false;
        sample::for_each_quad(
            terrain,
            terrain.height_res,
            obb.get_point(-1.0, 0.0, -1.0),
            obb.get_point(1.0, 0.0, -1.0),
            obb.get_point(-1.0, 0.0, 1.0),
            obb.get_point(1.0, 0.0, 1.0),
            |x, z| {
                if world.sampler.get_height_at(x, z) >= min {
                    fail = true;
                }
            },
        );
        if fail {
            return false;
        }
    }
    true
}
