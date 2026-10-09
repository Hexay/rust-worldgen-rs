//! `IsValidPrefabPlacement` — the compiler-generated local function
//! `<Process>g__IsValidPrefabPlacement|...`, and the three `EnvironmentVolumeEx` helpers it calls.
//!
//! ```csharp
//! Vector3 vector22 = Vector3.up * 9f;
//! Vector3 vector23 = Vector3.up * (LinkTransition + 1f);
//! if (!prefab.CheckEnvironmentVolumesBelowAltitude(pos + vector22, rot, scale, Underground, Entrance)
//!  && !prefab.CheckEnvironmentVolumesInsideTerrain (pos + vector22, rot, scale, TrainTunnels, Entrance))
//!     return false;
//! if (prefab.CheckEnvironmentVolumes(pos + vector23, rot, scale, type)) return false;
//! if (prefab.CheckEnvironmentVolumes(pos,            rot, scale, type)) return false;
//! return true;
//! ```
//!
//! The first line is height-map only and portable outright. The two `CheckEnvironmentVolumes` calls
//! are the PhysX gate: `Transform.CheckEnvironmentVolumes` → `EnvironmentManager.Check(obb, type)` →
//! `Physics.OverlapBoxNonAlloc`, answered offline by [`crate::prefab::envvolume`].
//!
//! Every one of them iterates the prefab's own `EnvironmentVolume` children with
//! `GetComponentsInChildren(includeInactive: true)`, builds `OBB(volume.transform, Bounds(Center,
//! Size))` and then `OBB.Transform(pos, scale, rot)` — the same construction the sibling stage's
//! `check_outside_terrain` uses, and the same one `env_volume_checks.json` records verbatim.
//!
//! **`BelowAltitude` and `InsideTerrain` return `true` on an empty volume list, and the guard is an
//! `&&` of two negations** — so a prefab with no `EnvironmentVolume` at all passes the first line
//! trivially. `AboveAltitude`/`BelowAltitude` differ from `Outside`/`InsideTerrain` in one more way
//! worth spelling: they take no `padding`, and their `altitude` default is `0f`.

use crate::prefab::envvolume::{Answer, Scene};
use crate::unity::gjk::{Bounds, Obb};
use crate::unity::quat::Quat;
use crate::terrain::sample::Sampler;
use crate::stagekit::dungeon::base_dump::EnvVolume;
use crate::unity::obb;
use crate::unity::{v3, Vec3};

/// `EnvironmentType` bits this stage names.
pub(crate) const UNDERGROUND: i32 = 0x1;
pub(crate) const BUILDING: i32 = 0x2;
pub(crate) const TRAIN_TUNNELS: i32 = 0x20;
pub(crate) const ENTRANCE: i32 = 0x1000;

/// `Vector3.up * 9f` and `Vector3.up * (LinkTransition + 1f)`, in the order the local function
/// declares them. `LinkTransition` is 9, so the second is 10 — spelled from the field rather than
/// folded, because both are scene-serialised and a map could change either.
fn offsets(link_transition: f32) -> (Vec3, Vec3) {
    (v3(0.0, 9.0, 0.0), v3(0.0, (f64::from(link_transition) + 1.0) as f32, 0.0))
}

/// The candidate's volumes, posed. `OBB(Transform, Bounds)` then `OBB.Transform(pos, scale, rot)` —
/// note that `Transform` leaves the axes stale, which `ToBounds`/`GetPoint` then read.
fn posed(volume: &EnvVolume, pos: Vec3, rot: Quat, scale: Vec3) -> Obb {
    let local = Obb::new(
        volume.position,
        volume.lossy_scale,
        volume.rotation,
        Bounds::from_size(volume.center, volume.size),
    );
    obb::transform(&local, pos, scale, rot)
}

/// `CheckEnvironmentVolumesBelowAltitude(.., typeRequire, typeIgnore, altitude: 0f)` — false as soon
/// as a required volume's world AABB reaches the altitude.
pub(crate) fn below_altitude(
    volumes: &[EnvVolume],
    pos: Vec3,
    rot: Quat,
    scale: Vec3,
    require: i32,
    ignore: i32,
) -> bool {
    if volumes.is_empty() {
        return true;
    }
    for volume in volumes {
        if volume.kind & require == 0 || volume.kind & ignore != 0 {
            continue;
        }
        if obb::to_bounds(&posed(volume, pos, rot, scale)).1.y >= 0.0 {
            return false;
        }
    }
    true
}

/// `CheckEnvironmentVolumesInsideTerrain(.., padding: 0f)` — false if any terrain sample under a
/// required volume's footprint is at or below its top. The four corners go to the rasteriser in the
/// C#'s own order, which is winding-sensitive.
pub(crate) fn inside_terrain(
    sampler: &Sampler,
    volumes: &[EnvVolume],
    pos: Vec3,
    rot: Quat,
    scale: Vec3,
    require: i32,
    ignore: i32,
) -> bool {
    if volumes.is_empty() {
        return true;
    }
    let terrain = sampler.terrain;
    for volume in volumes {
        if volume.kind & require == 0 || volume.kind & ignore != 0 {
            continue;
        }
        let obb = posed(volume, pos, rot, scale);
        let max = obb::to_bounds(&obb).1.y;
        let mut fail = false;
        crate::terrain::sample::for_each_quad(
            terrain,
            terrain.height_res,
            obb.get_point(-1.0, 0.0, -1.0),
            obb.get_point(1.0, 0.0, -1.0),
            obb.get_point(-1.0, 0.0, 1.0),
            obb.get_point(1.0, 0.0, 1.0),
            |x, z| {
                if sampler.get_height_at(x, z) <= max {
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

/// `Transform.CheckEnvironmentVolumes(pos, rot, scale, type)` — true when **any** of the prefab's
/// own volumes overlaps a scene volume of a matching type. Unlike the two above, this one applies no
/// type filter to the prefab's volumes: every child is queried and the mask is applied to what the
/// scene returns.
///
/// An [`Answer::Undecided`] is an error, never a `false`. At order 49 it cannot happen — the whole
/// queryable set is `BoxCollider` at both sizes — so reaching it means the scene changed shape and
/// the caller must stop rather than guess.
pub(crate) fn check_environment_volumes(
    scene: &Scene,
    volumes: &[EnvVolume],
    pos: Vec3,
    rot: Quat,
    scale: Vec3,
    type_mask: i32,
) -> Result<bool, String> {
    for volume in volumes {
        match scene.check(&posed(volume, pos, rot, scale), type_mask) {
            Answer::Hit => return Ok(true),
            Answer::Miss => {}
            Answer::Undecided(v) => {
                return Err(format!(
                    "{} ({}) survives the broad phase and has no exact overlap test",
                    v.name, v.collider_kind
                ))
            }
        }
    }
    Ok(false)
}

/// The local function itself.
pub(crate) fn is_valid_prefab_placement(
    sampler: &Sampler,
    scene: &Scene,
    volumes: &[EnvVolume],
    link_transition: f32,
    pos: Vec3,
    rot: Quat,
    scale: Vec3,
    type_mask: i32,
) -> Result<bool, String> {
    let (up9, up_transition) = offsets(link_transition);
    let raised = pos + up9;
    if !below_altitude(volumes, raised, rot, scale, UNDERGROUND, ENTRANCE)
        && !inside_terrain(sampler, volumes, raised, rot, scale, TRAIN_TUNNELS, ENTRANCE)
    {
        return Ok(false);
    }
    if check_environment_volumes(scene, volumes, pos + up_transition, rot, scale, type_mask)? {
        return Ok(false);
    }
    if check_environment_volumes(scene, volumes, pos, rot, scale, type_mask)? {
        return Ok(false);
    }
    Ok(true)
}
