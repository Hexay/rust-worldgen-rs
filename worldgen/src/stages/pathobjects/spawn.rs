//! `PathList.SpawnObject` and the two path samplers every pass shares.
//!
//! The draw is split from the placement because the neighbour pass has to run
//! `ApplySequenceReplacement` between them — it may spawn a prefab other than the one the seed
//! selected, without redrawing.

use super::{scale_of, World};
use crate::prefab::assetrules::LoadedPrefab;
use crate::prefab::decor_component;
use crate::stagekit::path::PathList;
use crate::unity::quat::Quat;
use crate::math::seed;
use crate::prefab::spawnfilter::SpawnFilter;
use crate::prefab::terrainmodifier;
use crate::prefab::terrainfootprint::HeightMap;
use crate::prefab::terrainplacement;
use crate::unity::Vec3;

/// `SpawnObject(ref seed, prefabs, position, rotation, filter)` — draw, then spawn what was drawn.
pub(super) fn spawn_object(
    world: &mut World,
    prefabs: &[LoadedPrefab],
    position: Vec3,
    rotation: Quat,
    filter: Option<&SpawnFilter>,
) -> bool {
    if prefabs.is_empty() {
        return false;
    }
    let index = seed::range_i32(&mut world.seed, 0, prefabs.len() as i32) as usize;
    spawn_chosen(world, prefabs, index, position, rotation, filter)
}

/// The half of `SpawnObject` after the draw: jitter, anchor, stamp.
pub(super) fn spawn_chosen(
    world: &mut World,
    prefabs: &[LoadedPrefab],
    index: usize,
    position: Vec3,
    rotation: Quat,
    filter: Option<&SpawnFilter>,
) -> bool {
    let prefab = &prefabs[index];

    let mut pos = position;
    let mut rot = rotation;
    let mut scale = scale_of(prefab);
    {
        let sampler = world.sampler();
        decor_component::apply(
            &prefab.decor,
            &sampler,
            world.world_seed,
            &mut pos,
            &mut rot,
            &mut scale,
            &mut decor_component::no_trace(),
        );
        if !crate::prefab::terrainanchor::apply(&prefab.anchors, &sampler, filter, &mut pos, rot, scale) {
            return false;
        }
    }

    // 27148878: `HeightBlendOverlapsTopology(.., RIVER)`, then `CheckTerrainFootprint`, then
    // `FillTerrainFootprint` — all on the pre-`AddPrefab` rotation, and a reject records nothing.
    if height_blend_overlaps_river(world, prefab, pos, rot, scale) {
        return false;
    }
    if let Some(footprint) = world.footprints.get(&prefab.id) {
        let map = HeightMap { terrain: world.terrain, height: &world.maps.height };
        if !footprint.check(&map, pos, rot, scale) {
            return false;
        }
        footprint.fill(world.terrain, &mut world.maps.height, pos, rot, scale);
    }

    // `World.AddPrefab` re-derives the rotation before spawning:
    //
    //     rotation = Quaternion.Euler(rotation.eulerAngles);
    //
    // It is **not** a no-op: a placement is sensitive to it (a modifier disc is not), and the
    // game applies it to every spawn, so this does too.
    //
    // Recorded before the round trip, because `Serialization.AddPrefab` runs on the line above it
    // and keeps the raw rotation — see `crate::formats::addprefab`.
    let record = crate::formats::addprefab::Added::new(&world.path_name, prefab.id, pos, rot, scale);
    world.added.push(record);

    let euler = rot.euler_angles();
    rot = Quat::euler(euler.x, euler.y, euler.z);

    // Placements first, then modifiers: `World.SpawnPrefab`'s order, and observable because a
    // placement's `AutoCliffTopology` pass and a modifier's `TerrainTopologyAdd` write the same map.
    for placement in &prefab.placements {
        // `&world.textures` and `&mut world.maps` are disjoint fields, so this needs no dance.
        // The loader proved every guid present before the walk started, so an error here is a bug
        // in the port rather than a missing map — and a half-written stamp must not be scored.
        terrainplacement::apply::apply(placement, &world.textures, &mut world.maps, pos, rot, scale)
            .unwrap_or_else(|e| panic!("{}: {e}", prefab.name));
    }

    let modifiers = prefab.modifiers.clone();
    terrainmodifier::apply_all(&mut world.modifier_maps(), &modifiers, pos, rot, scale);

    world.spawned.push(crate::formats::spawns::Spawned {
        id: prefab.id,
        name: prefab.name.clone(),
        position: pos,
        rotation: rot,
        scale,
    });
    true
}

/// `HeightBlendOverlapsTopology(pos, rot, scale, 16384)` — River, hard-coded in `PathList`. See
/// [`terrainplacement::blend`].
fn height_blend_overlaps_river(world: &World, prefab: &LoadedPrefab, pos: Vec3, rot: Quat, scale: Vec3) -> bool {
    const RIVER: i32 = 16384;
    prefab.placements.iter().any(|placement| {
        let blend = Some(placement.guids.blendmap.as_str())
            .filter(|guid| !guid.is_empty())
            .and_then(|guid| world.textures.get(guid));
        terrainplacement::blend::BlendCells::new(placement, blend).is_some_and(|cells| {
            cells.overlaps(world.terrain, &world.maps.topology, pos, rot, scale, RIVER)
        })
    })
}

/// `Spline ? GetPointCubicHermite(d) : GetPoint(d)` — which sampler a path uses is scene state.
pub(super) fn point_on(path: &PathList, at: f32) -> Vec3 {
    if path.spline {
        path.path.get_point_cubic_hermite(at)
    } else {
        path.path.get_point(at)
    }
}

pub(super) fn normalized(world: &World, at: Vec3) -> (f32, f32) {
    let sampler = world.sampler();
    (sampler.normalize_x(at.x), sampler.normalize_z(at.z))
}
