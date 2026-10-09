//! The `BasicObject` passes: `TrimStart`, `TrimEnd`, `SpawnStart`, `SpawnEnd`.
//!
//! All four share one geometry — three candidate slots at the path end, centre and both shoulders —
//! and differ only in what they do with it. `SpawnStart` takes the first slot that anchors and
//! draws a prefab for it; `TrimStart` takes the first node where *every* prefab in the folder
//! anchors, draws nothing, and moves `MinIndex` there instead.
//!
//! The two marches live in [`super::march`]; the draw-and-stamp half in [`super::spawn`].

use super::objects::{BasicObject, Placement};
use super::spawn::spawn_object;
use super::{scale_of, World, PLACEMENTS};
use crate::prefab::assetrules::LoadedPrefab;
use crate::unity::lookrotation::look_rotation;
use crate::stagekit::path::PathList;
use crate::unity::quat::Quat;
use crate::unity::{v3, Vec3};

/// `TrimStart` — the first node of the leading quarter where the start object fits.
pub(crate) fn trim_start(world: &mut World, path: &mut PathList, object: &BasicObject, prefabs: &[LoadedPrefab]) {
    if !path.start || object.folder.is_empty() || prefabs.is_empty() {
        return;
    }
    let quarter = path.path.points.len() / 4;
    let min = path.path.min_index();
    for i in 0..quarter as i32 {
        let pos = path.path.points[(min + i) as usize];
        let dir = path.path.tangents[(min + i) as usize];
        if check_objects(world, path, pos, dir, object, prefabs) {
            let max = path.path.max_index();
            path.path.trim = Some((min + i, max));
            break;
        }
    }
}

/// `TrimEnd`, walking inward from `MaxIndex`.
pub(crate) fn trim_end(world: &mut World, path: &mut PathList, object: &BasicObject, prefabs: &[LoadedPrefab]) {
    if !path.end || object.folder.is_empty() || prefabs.is_empty() {
        return;
    }
    let quarter = path.path.points.len() / 4;
    let max = path.path.max_index();
    for i in 0..quarter as i32 {
        let pos = path.path.points[(max - i) as usize];
        let dir = -path.path.tangents[(max - i) as usize];
        if check_objects(world, path, pos, dir, object, prefabs) {
            let min = path.path.min_index();
            path.path.trim = Some((min, max - i));
            break;
        }
    }
}

pub(crate) fn spawn_start(world: &mut World, path: &PathList, object: &BasicObject, prefabs: &[LoadedPrefab]) {
    if !path.start || object.folder.is_empty() || prefabs.is_empty() {
        return;
    }
    let pos = path.path.start_point();
    let dir = path.path.start_tangent();
    spawn_basic(world, path, pos, dir, object, prefabs);
}

pub(crate) fn spawn_end(world: &mut World, path: &PathList, object: &BasicObject, prefabs: &[LoadedPrefab]) {
    if !path.end || object.folder.is_empty() || prefabs.is_empty() {
        return;
    }
    let pos = path.path.end_point();
    let dir = -path.path.end_tangent();
    spawn_basic(world, path, pos, dir, object, prefabs);
}

/// The three candidate slots a `BasicObject` tries: centre, one side, the other. The first one that
/// both passes the filter and anchors successfully wins, and the rest are never drawn for.
fn spawn_basic(
    world: &mut World,
    path: &PathList,
    pos: Vec3,
    dir: Vec3,
    object: &BasicObject,
    prefabs: &[LoadedPrefab],
) {
    for (_, rotation, candidate) in basic_candidates(world, path, pos, dir, object) {
        let Some(candidate) = candidate else { continue };
        if spawn_object(world, prefabs, candidate, rotation, Some(&object.filter)) {
            break;
        }
    }
}

/// `CheckObjects` — the same three slots, but every prefab in the folder must anchor rather than
/// one, and nothing is spawned and no seed is drawn.
fn check_objects(
    world: &mut World,
    path: &PathList,
    pos: Vec3,
    dir: Vec3,
    object: &BasicObject,
    prefabs: &[LoadedPrefab],
) -> bool {
    for (_, rotation, candidate) in basic_candidates(world, path, pos, dir, object) {
        let Some(candidate) = candidate else { continue };
        let sampler = world.sampler();
        let mut all = true;
        for prefab in prefabs {
            let mut at = candidate;
            if !crate::prefab::terrainanchor::apply(
                &prefab.anchors,
                &sampler,
                Some(&object.filter),
                &mut at,
                rotation,
                scale_of(prefab),
            ) {
                all = false;
                break;
            }
        }
        if all {
            return true;
        }
    }
    false
}

/// The shared body of `SpawnObject(BasicObject)` and `CheckObjects(BasicObject)`: three slots, each
/// sunk to the terrain and filtered, with the rotation the slot implies. `None` marks a slot the
/// `Placement` skips or the filter rejected, which still occupies its index.
fn basic_candidates(
    world: &World,
    path: &PathList,
    pos: Vec3,
    dir: Vec3,
    object: &BasicObject,
) -> Vec<(usize, Quat, Option<Vec3>)> {
    let dir = if object.align_to_normal { dir } else { dir.xz3d().normalized() };
    let arm = crate::unity::quat::rot90().rotate(dir) * (path.width * 0.5 + object.offset);
    let sampler = world.sampler();

    (0..PLACEMENTS.len())
        .map(|i| {
            let rotation = if i == 2 {
                look_rotation(super::rot180().rotate(dir), v3(0.0, 1.0, 0.0))
            } else {
                look_rotation(dir, v3(0.0, 1.0, 0.0))
            };
            let skipped = (object.placement == Placement::Center && i != 0)
                || (object.placement == Placement::Side && i == 0);
            if skipped {
                return (i, rotation, None);
            }
            let mut at = pos + arm * PLACEMENTS[i];
            if object.height_to_terrain {
                at.y = sampler.get_height(at);
            }
            let passes = object.filter.factor(
                &sampler,
                sampler.normalize_x(at.x),
                sampler.normalize_z(at.z),
                true,
                0.0,
            ) > 0.5;
            (i, rotation, passes.then_some(at))
        })
        .collect()
}
