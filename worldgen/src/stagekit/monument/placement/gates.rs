//! The gates after `CheckPlacement`: dungeon snap, unported rule arrays, environment volumes, boat path.

use crate::unity::quat::Quat;
use crate::terrain::sample::Sampler;
use crate::unity::Vec3;

use super::{Prefab, World};

/// The dungeon-entrance block between `CheckPlacement` and the second gate run. Snaps `pos` onto
/// the link grid by the delta the entrance anchor moves, and re-points `dungeon_pos` at the snapped
/// anchor — which is what `GetDistanceInfo` measures the next candidate against.
///
/// `IsValidSpawnPosition` runs on the snapped anchor and rejects — see
/// [`crate::prefab::dungeon::DungeonEntrance::is_valid_spawn_position`] for what it measures and for why the
/// uncaptured `DungeonVolume` offset is taken as zero. `pos` is mutated **before** the reject, which
/// is invisible here only because a rejected candidate never reads it again.
pub(super) fn snap_dungeon_entrance(
    prefab: &Prefab,
    pos: &mut Vec3,
    dungeon_pos: &mut Vec3,
    rot: Quat,
    scale: Vec3,
    world_size: f32,
) -> bool {
    let Some(entrance) = prefab.dungeon_entrance else {
        return true;
    };
    let anchor = entrance.anchor(*pos, rot, scale);
    let snapped = entrance.snap(anchor);
    pos.x += snapped.x - anchor.x;
    pos.y += snapped.y - anchor.y;
    pos.z += snapped.z - anchor.z;
    if !entrance.is_valid_spawn_position(snapped, world_size) {
        return false;
    }
    *dungeon_pos = snapped;
    true
}

/// `!prefab.HeightBlendOverlapsTopology(pos, rot, scale, mask)` — the first term of the block after
/// the snap. See [`crate::prefab::terrainplacement::blend`].
pub(super) fn height_blend_clear(prefab: &Prefab, sampler: &Sampler, pos: Vec3, rot: Quat, scale: Vec3) -> bool {
    let Some(blend) = &prefab.height_blend else { return true };
    !blend
        .placements
        .iter()
        .any(|cells| cells.overlaps(sampler.terrain, sampler.topology, pos, rot, scale, blend.mask))
}

/// The rule arrays with no ported body (`ApplyWaterChecks`, `ApplyEnvironmentVolumeChecks`). Each
/// begins `if (array.Length == 0) return true`; a prefab that does carry rules is counted into
/// `skipped` rather than passed, so the stage reports as untested. See docs/spec/PLACEMENT-SPEC.md §4.
pub(super) fn empty_rule_gates(prefab: &Prefab, skipped: &mut usize) -> bool {
    if prefab.has_unported_rules {
        *skipped += 1;
    }
    true
}

/// `!prefab.ApplyEnvironmentVolumeChecks(pos, rot, scale)` — the third term of the second gate block.
/// The labs carry one; it only bites once relaxed spacing lets them near a train tunnel.
/// `skipped` counts candidates with no scene to ask, the same over-accepting reading as below.
pub(super) fn environment_volume_checks(prefab: &Prefab, world: World, pos: Vec3, rot: Quat, scale: Vec3, skipped: &mut usize) -> bool {
    if prefab.environment_volume_checks.is_empty() {
        return true;
    }
    let Some(scene) = world.env_volumes else {
        *skipped += 1;
        return true;
    };
    crate::prefab::envvolume::apply(&prefab.environment_volume_checks, scene, pos, rot, scale).unwrap_or_else(|_| {
        *skipped += 1;
        true
    })
}

/// `prefab.CheckEnvironmentVolumes(pos, rot, scale, Underground | TrainTunnels)` — the fourth term
/// of the second gate block, and **the only gate here that reads no rule array**, so nothing about a
/// prefab predicts whether it fires. Un-negated in the C# `||` chain: true means reject.
///
/// `Transform.CheckEnvironmentVolumes` walks the prefab's own `EnvironmentVolume` *children* —
/// `MonoBehaviour`s reached by `GetComponentsInChildren`, not `PrefabAttribute`s, so
/// `Attribute.FindAll` cannot see them and `MonumentDump` walks the transform the way
/// `Snapshots.Connects` does. Each one's `Center`/`Size` is composed against the candidate
/// transform and asked of the scene; see [`crate::prefab::envvolume::check_volumes`].
///
/// `skipped` counts the candidates that reached the gate with nothing to evaluate it against — a
/// trace with no `env_volumes.json`, or a scene volume whose collider has no exact overlap test.
/// Non-zero means the port over-accepts, the same reading as the counters either side.
pub(super) fn environment_volumes(
    prefab: &Prefab,
    world: World,
    pos: Vec3,
    rot: Quat,
    scale: Vec3,
    skipped: &mut usize,
) -> bool {
    if prefab.environment_volumes.is_empty() {
        return true;
    }
    let Some(scene) = world.env_volumes else {
        *skipped += 1;
        return true;
    };
    match crate::prefab::envvolume::check_volumes(
        &prefab.environment_volumes,
        scene,
        pos,
        rot,
        scale,
        crate::prefab::envvolume::UNDERGROUND | crate::prefab::envvolume::TRAIN_TUNNELS,
    ) {
        Ok(overlaps) => !overlaps,
        Err(_) => {
            *skipped += 1;
            true
        }
    }
}

/// The last gate in `Process`: every `TerrainPathConnect` of type `Boat` must be reachable from the
/// map edge over `TerrainPath.CreateBoatCostmap(4f)`, or the candidate is dropped. Ported in
/// [`crate::stagekit::monument::boatpath`].
///
/// `skipped` still counts candidates that reach the gate with no water map, which is the untested
/// reading rather than a pass — see [`crate::stagekit::monument::boatpath::BoatPath::accepts`].
#[allow(clippy::too_many_arguments)]
pub(super) fn boat_path(
    prefab: &Prefab,
    world: World,
    sampler: &Sampler,
    pos: Vec3,
    rot: Quat,
    scale: Vec3,
    skipped: &mut usize,
) -> bool {
    if prefab.boat_connects.is_empty() {
        return true;
    }
    let Some(boat) = world.boat else {
        *skipped += 1;
        return true;
    };
    let before = boat.skipped();
    let accepts = boat.accepts(sampler, &prefab.boat_connects, pos, rot, scale);
    *skipped += boat.skipped() - before;
    accepts
}
