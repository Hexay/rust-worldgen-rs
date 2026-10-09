use crate::formats::json::Value;
use crate::unity::quat::{self, Quat};
use crate::unity::obb::obb_from_size;
use crate::unity::Vec3;

use super::parse::{quaternion, vec3};
use super::{Answer, Scene};

/// `EnvironmentType`, as the probe writes it — `ToString()` on a `[Flags]` enum, so either an
/// integer or a comma-separated name list. An unrecognised name is an error: a silently dropped
/// flag turns a rejection into an acceptance.
pub(crate) const TYPES: [(&str, i32); 13] = [
    ("Underground", 0x1),
    ("Building", 0x2),
    ("Outdoor", 0x4),
    ("Elevator", 0x8),
    ("PlayerConstruction", 0x10),
    ("TrainTunnels", 0x20),
    ("UnderwaterLab", 0x40),
    ("Submarine", 0x80),
    ("BuildingDark", 0x100),
    ("BuildingVeryDark", 0x200),
    ("NoSunlight", 0x400),
    ("SpatiallyAware", 0x800),
    ("Entrance", 0x1000),
];

/// One `EnvironmentVolumeCheck` attribute off a prefab, as `decor.json` records it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PrefabCheck {
    pub(crate) type_flags: i32,
    pub(crate) center: Vec3,
    pub(crate) size: Vec3,
    /// The attribute's own pose inside the prefab. `worldPosition` is prefab-local despite the
    /// name — `PrefabAttribute` resolves it against the prefab root, not the scene.
    pub(crate) world_position: Vec3,
    pub(crate) world_rotation: Quat,
}

/// `Prefab.ApplyEnvironmentVolumeChecks` via `EnvironmentVolumeCheckEx`, verbatim:
///
/// ```text
/// a      = worldPosition + worldRotation * Center
/// vector = rot * Vector3.Scale(a, scale)
/// obb    = new OBB(pos + vector, Vector3.Scale(Size, scale), rot)
/// if (EnvironmentManager.Check(obb, Type)) return false;
/// ```
///
/// Note what the OBB does *not* use: `worldRotation` orients the centre offset only, and the box
/// itself is oriented by the placement's `rot`. An empty attribute array returns true without
/// touching the scene, which is the common case.
pub(crate) fn apply(
    checks: &[PrefabCheck],
    scene: &Scene,
    pos: Vec3,
    rot: Quat,
    scale: Vec3,
) -> Result<bool, String> {
    for check in checks {
        let a = check.world_position + check.world_rotation.rotate(check.center);
        let vector = rot.rotate(quat::scale(a, scale));
        let obb = obb_from_size(pos + vector, quat::scale(check.size, scale), rot);
        match scene.check(&obb, check.type_flags) {
            Answer::Hit => return Ok(false),
            Answer::Miss => {}
            // A guess either way changes the map. Stop instead.
            Answer::Undecided(volume) => {
                return Err(format!(
                    "{} ({}) survives the broad phase and has no exact overlap test",
                    volume.name, volume.collider_kind
                ))
            }
        }
    }
    Ok(true)
}

/// One `EnvironmentVolume` **component** under a prefab, as `monuments.json`'s
/// `environmentVolumes` records it. Distinct from [`PrefabCheck`], which is a `PrefabAttribute`:
/// this is a `MonoBehaviour` reached by `GetComponentsInChildren(includeInactive: true)`, and the
/// pose is the component transform's own, resolved inside the prefab.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PrefabVolume {
    pub(crate) center: Vec3,
    pub(crate) size: Vec3,
    pub(crate) position: Vec3,
    pub(crate) rotation: Quat,
    pub(crate) lossy_scale: Vec3,
}

/// `Transform.CheckEnvironmentVolumes(pos, rot, scale, type)` — **true means overlap, which every
/// caller treats as a reject**, unlike [`apply`] above.
///
/// ```text
/// obb = new OBB(volume.transform, new Bounds(Center, Size))   // pose from the COMPONENT transform
/// obb.Transform(pos, scale, rot)
/// if (EnvironmentManager.Check(obb, type)) return true;
/// ```
///
/// `OBB.Transform` leaves `forward`/`right`/`up` pointing along the *pre*-transform rotation, which
/// is a live bug in the game and deliberately not reproduced: the query is
/// `Physics.OverlapBoxNonAlloc(position, extents, buf, rotation, ..)`, which reads position,
/// extents and rotation only, so the stale axes never reach PhysX.
pub(crate) fn check_volumes(
    volumes: &[PrefabVolume],
    scene: &Scene,
    pos: Vec3,
    rot: Quat,
    scale: Vec3,
    type_mask: i32,
) -> Result<bool, String> {
    for volume in volumes {
        let local = volume.position + volume.rotation.rotate(quat::scale(volume.lossy_scale, volume.center));
        let extents = quat::scale(scale, quat::scale(volume.lossy_scale, volume.size * 0.5));
        let obb = obb_from_size(
            pos + rot.rotate(quat::scale(scale, local)),
            extents * 2.0,
            volume.rotation.mul(rot),
        );
        match scene.check(&obb, type_mask) {
            Answer::Hit => return Ok(true),
            Answer::Miss => {}
            Answer::Undecided(hit) => {
                return Err(format!(
                    "{} ({}) survives the broad phase and has no exact overlap test",
                    hit.name, hit.collider_kind
                ))
            }
        }
    }
    Ok(false)
}

/// The `environmentVolumes` array of a `monuments.json` record.
pub(crate) fn read_volumes(entries: &[Value]) -> Result<Vec<PrefabVolume>, String> {
    entries
        .iter()
        .map(|entry| {
            Ok(PrefabVolume {
                center: vec3(entry, "center")?,
                size: vec3(entry, "size")?,
                position: vec3(entry, "position")?,
                rotation: quaternion(entry, "rotation")?,
                lossy_scale: vec3(entry, "lossyScale")?,
            })
        })
        .collect()
}

/// The `environmentVolumeChecks` array of a `decor.json` record.
pub(crate) fn read_checks(entries: &[Value]) -> Result<Vec<PrefabCheck>, String> {
    entries
        .iter()
        .map(|entry| {
            let text = entry
                .get("Type")
                .and_then(Value::string)
                .ok_or("EnvironmentVolumeCheck has no Type")?;
            Ok(PrefabCheck {
                type_flags: crate::terrain::flags::parse(text, &TYPES)?,
                center: vec3(entry, "Center")?,
                size: vec3(entry, "Size")?,
                world_position: vec3(entry, "worldPosition")?,
                world_rotation: quaternion(entry, "worldRotation")?,
            })
        })
        .collect()
}
