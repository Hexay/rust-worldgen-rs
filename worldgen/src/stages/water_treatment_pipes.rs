//! `PlaceWaterTreatmentPipes` — decor around the water treatment plant, gated on the plant existing.
//!
//! The base class changed with the build. On 287 it derives from `PlaceDecorUniform` and runs
//! [`crate::stages::decor::uniform::run_with`]; on 25129933 it derives from `PlaceDecorRoadside` and runs
//! [`crate::stages::decor::roadside::run`]. [`run`] dispatches on the stage record's fields. `placed_before`
//! sums raw stage records, which is correct only before the vines' derived/declaring order pair —
//! see [`super::jungle_vines`].

use crate::formats::json::Value;
use crate::stagekit::{StageCtx, StageOut};

/// Two gates on top of the base walk.
///
/// The stage runs at all only when a water treatment plant was placed, and it then refuses any
/// position inside a **doubled** monument box: `new Bounds(m.Bounds.center, m.Bounds.size * 2f)`,
/// which is twice the extent about the same centre, not the `obbBounds` a monument carries.
pub(crate) fn run(ctx: &StageCtx) -> Result<StageOut, String> {
    // Absence, not failure — the capture wins wherever one exists, because that is what the scored
    // rows were scored against.
    let landmarks = ctx.input_dir.join("landmarks.json");
    let monuments = if landmarks.is_file() {
        crate::stagekit::monument::landmarks::boxes(&landmarks)?
    } else {
        crate::stagekit::monument::landmarks::derived_boxes(ctx)?
    };
    let exists = monuments.iter().any(|(name, _)| name.contains("water_treatment"));
    if !exists {
        // `doesWaterTreatmentExist` false: Process returns before base.Process, so nothing moves.
        // Claimed rather than skipped — an unclaimed stage is a failure, not a pass.
        return Ok(StageOut {
            height: Some(ctx.input.height.clone()),
            topology: Some(ctx.input.topology.clone()),
            splat: Some(ctx.input.splat.clone()),
            ..Default::default()
        });
    }
    if let Some(instance) = crate::stages::decor::roadside::Instance::read(ctx.fields)? {
        let padding = ctx.fields.get("PreventBuildingPadding").and_then(Value::f32).unwrap_or(2.0);
        let volumes = crate::stagekit::monument::preventbuilding::Library::open(&ctx.inputs.bakes)?
            .volumes(placed_before(ctx)?.iter().map(|(n, p, r, s)| (n.as_str(), *p, *r, *s)))?;
        crate::say!("  {} PreventBuildingMonumentTag volume(s)", volumes.len());
        return crate::stages::decor::roadside::run(ctx, &instance, &|pos| {
            crate::stagekit::monument::preventbuilding::is_valid(&volumes, padding, pos)
        });
    }
    let boxes: Vec<crate::unity::gjk::Obb> = monuments.into_iter().map(|(_, obb)| obb).collect();
    crate::stages::decor::uniform::run_with(ctx, &|pos| !boxes.iter().any(|obb| obb.contains(pos)))
}

/// Every prefab spawned before this order as `(asset path, position, stored rotation, scale)` —
/// this run's own spawns, or the capture's `spawnTimings` prefix, which is in append order and whose
/// length before this order is the sum of the earlier stage records' `addPrefab`.
fn placed_before(ctx: &StageCtx) -> Result<Vec<(String, crate::unity::Vec3, crate::unity::quat::Quat, crate::unity::Vec3)>, String> {
    if !ctx.spawns.is_empty() {
        let rules = ctx.asset_rules()?;
        return Ok(ctx
            .spawns
            .iter()
            .filter_map(|spawn| {
                let name = rules.by_id(spawn.id)?.name.clone();
                Some((name, spawn.position, crate::stagekit::monument::connects::stored_rotation(spawn), spawn.scale))
            })
            .collect());
    }
    let path = ctx.trace.join("stages.jsonl");
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut count = 0usize;
    for line in text.lines().filter(|l| l.contains("\"kind\":\"stage\"")) {
        let record = crate::formats::json::parse(line).map_err(|e| format!("{}: {e}", path.display()))?;
        if record.get("order").and_then(crate::formats::json::Value::i64).is_some_and(|o| o < i64::from(ctx.order)) {
            count += record.get("addPrefab").and_then(crate::formats::json::Value::i64).unwrap_or(0) as usize;
        }
    }
    let spawned = crate::formats::spawns::read(ctx.trace)?;
    if spawned.len() < count {
        return Err(format!("{} spawns recorded, {count} expected before order {}", spawned.len(), ctx.order));
    }
    Ok(spawned
        .into_iter()
        .take(count)
        .map(|s| (s.name, s.position, s.rotation.normalize_safe(), s.scale))
        .collect())
}
