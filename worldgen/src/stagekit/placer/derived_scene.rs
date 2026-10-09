//! The `EnvironmentVolume` scene for a stage with no capture behind it, composed from the run's own
//! placements and the baked library.

use crate::prefab::envvolume::bake::{scene_from_placements, Library};
use crate::prefab::envvolume::Scene;
use crate::stagekit::StageCtx;
use crate::unity::quat::Quat;
use crate::unity::Vec3;

/// The scene's volume set for a stage with no capture behind it.
///
/// The single entry point for every caller that needs a derived scene — the monument selection and
/// the cliff/decor placers both do, and two copies of this would drift.
pub(crate) fn scene_from_ctx(ctx: &StageCtx) -> Result<Scene, String> {
    scene_from_ctx_and(ctx, &[])
}

/// The same scene plus placements this stage has made since it started, for a mid-stage query.
///
/// `GenerateDungeonGrid` is the only caller: its phase 7 runs *after* the link chains have spawned
/// and *before* the cells do, so it queries a set that is neither the stage's entry scene nor its
/// exit one. See the ordering at `GenerateDungeonGrid.cs:740-747`.
pub(crate) fn scene_from_ctx_and(ctx: &StageCtx, extra: &[(String, Vec3, Quat, Vec3)]) -> Result<Scene, String> {
    let path = ctx.inputs.bakes.env_volumes.as_deref().ok_or_else(|| {
        "no env_volumes.json for this world and MAPX_ENV_VOLUMES is unset, so the \
         EnvironmentVolumeCheck gate has no scene to query — build the library with \
         tools/prefabbake (it needs --content content.bundle for the collider meshes)"
            .to_string()
    })?;
    let library = Library::shared(path)?;
    let rules = ctx.asset_rules()?;
    // Every prefab placed before this order, in call order. Empty under `chain` and `stage`, which
    // take the capture branch instead.
    let mut placements: Vec<(String, Vec3, Quat, Vec3)> = ctx
        .spawns
        .iter()
        .filter_map(|spawn| {
            let prefab = rules.by_id(spawn.id)?;
            Some((
                prefab.name.clone(),
                spawn.position,
                Quat::euler(spawn.euler.x, spawn.euler.y, spawn.euler.z),
                spawn.scale,
            ))
        })
        .collect();
    placements.extend_from_slice(extra);
    let scene = scene_from_placements(&placements, library)?;
    // The capture's whole size-1000 scene holds 221 active volumes, all from monuments. A derived
    // set far above that is gating sites the game never gates, and the symptom downstream is a
    // placer rejecting almost everything — which reads as a stage behaving, not as a bad scene.
    let queryable = scene.volumes.iter().filter(|v| v.queryable()).count();
    let unresolved = ctx.spawns.iter().filter(|s| rules.by_id(s.id).is_none()).count();
    let missing = placements.iter().filter(|(name, ..)| library.get(name).is_none()).count();
    crate::say_err!(
        "  env volumes: {} spawns ({unresolved} unknown to assetrules), {} placements \
         ({missing} absent from the library) -> {} volumes, {queryable} queryable",
        ctx.spawns.len(),
        placements.len(),
        scene.volumes.len()
    );
    Ok(scene)
}
