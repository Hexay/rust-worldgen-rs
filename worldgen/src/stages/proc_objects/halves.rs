//! Drivers for the height and water halves: library load, run, report, dump.

use std::sync::Arc;

use crate::stagekit::StageCtx;
use super::{height, registration, water};
use crate::prefab::assetrules::AssetRules;
use crate::formats::bake::height_maps::Library;
use crate::unity::physx::Kind;

/// The baked library (`MAPX_HEIGHT_MAPS`) and the rules that name each spawn's prefab in it.
///
/// No rules when there is no spawn to name — the schedule's first order, which would otherwise
/// wait on a merge nothing reads; see `pipeline::prefetch`.
pub(super) fn load_prefabs(ctx: &StageCtx) -> Result<(Arc<Library>, Option<Arc<AssetRules>>), String> {
    let Some(path) = ctx.inputs.bakes.height_maps.as_deref() else {
        return Err(
            "MAPX_HEIGHT_MAPS is unset, so the AddToHeightMap library is absent and the height \
             half cannot run — bake one with `prefabbake --write-heights out.json --content \
             content.bundle`"
                .to_string(),
        );
    };
    let library = Library::shared(path)?;
    let rules = if ctx.spawns.is_empty() { None } else { Some(ctx.asset_rules()?) };
    Ok((library, rules))
}

/// The water and topology layers, or `None` when there is nothing to run.
pub(super) type Water = Option<(Vec<i16>, Vec<i32>)>;

/// `None` rather than an empty run when there is nothing to run: unlike the other two halves this
/// one has no input to be missing. A world with no rivers and no library water has no water
/// objects, and claiming unchanged layers there would be a claim about a stage that did nothing.
fn water_run(ctx: &StageCtx, library: Option<&Library>) -> Option<water::Run> {
    let rivers = ctx.procedural.iter().any(|p| p.kind == Kind::Water);
    if !rivers && library.is_none_or(|library| library.total_water() == 0) {
        return None;
    }
    water::Run::new(ctx)
}

/// Both halves in registration order — see [`registration`]. The height result is returned whether
/// or not the height half succeeds.
pub(super) fn run_both(ctx: &StageCtx, library: &Library, rules: Option<&AssetRules>) -> (Result<Vec<i16>, String>, Water) {
    let mut heights = ctx.input.height.clone();
    let mut water = water_run(ctx, Some(library));
    let report = registration::walk(ctx, library, rules, &mut heights, water.as_mut());
    (finish_height(ctx, library, report, heights), water.map(|run| finish_water(ctx, run)))
}

/// The river chunks alone, over the boundary's height, when there is no library.
pub(super) fn run_rivers(ctx: &StageCtx) -> Water {
    let mut run = water_run(ctx, None)?;
    for placed in ctx.procedural.iter().filter(|p| p.kind == Kind::Water) {
        run.river(ctx, placed, &ctx.input.height);
    }
    Some(finish_water(ctx, run))
}

fn finish_water(ctx: &StageCtx, run: water::Run) -> (Vec<i16>, Vec<i32>) {
    let (water, topology, report) = run.finish();
    crate::say!(
        "  AddToWaterMap: {} objects ({} on prefabs), {} cells cast, {} raised, {} topology cells gained a bit",
        report.objects, report.prefab_objects, report.cells, report.raised, report.topology
    );
    if let Err(e) = dump_layer(ctx, "procobj-water.bin", &water) {
        crate::say!("  AddToWaterMap: {e}");
    }
    (water, topology)
}

/// Writes `layer` as little-endian shorts into `Debug::procobj_dump` when it is set.
fn dump_layer(ctx: &StageCtx, name: &str, layer: &[i16]) -> Result<(), String> {
    let Some(dir) = ctx.debug.procobj_dump.as_deref() else { return Ok(()) };
    let bytes: Vec<u8> = layer.iter().flat_map(|h| h.to_le_bytes()).collect();
    let path = dir.join(name);
    std::fs::write(&path, bytes).map_err(|e| format!("{}: {e}", path.display()))
}

/// The height half's report, dump and verdict.
fn finish_height(ctx: &StageCtx, library: &Library, report: height::Report, heights: Vec<i16>) -> Result<Vec<i16>, String> {
    dump_layer(ctx, "procobj-height.bin", &heights)?;
    crate::say!(
        "  AddToHeightMap: {} objects ({} from mesh stages) on {} prefabs, {} cells cast, {} raised",
        report.objects, report.runtime, report.prefabs, report.cells, report.raised
    );
    // The pose's own oracle — see `height::Report::pose_error`. Printed always: a silent pass hides
    // a wrong pose.
    crate::say!("  AddToHeightMap: worst pose-vs-matrix element {:.3e}", report.pose_error);
    // An id the rules cannot name resolves to no objects, which is indistinguishable from a prefab
    // that genuinely carries none — so it is reported rather than swallowed.
    if !report.unnamed.is_empty() {
        crate::say!(
            "  AddToHeightMap: {} spawn id(s) unknown to assetrules, e.g. {:?}",
            report.unnamed.len(),
            &report.unnamed[..report.unnamed.len().min(5)]
        );
    }
    // Nothing placed and no mesh chunk yet (the schedule's first order): nothing to raise, not starved.
    let empty_world = ctx.spawns.is_empty() && ctx.procedural.is_empty();
    if report.objects == 0 && !empty_world {
        return Err(format!(
            "no AddToHeightMap to run: the library names {} prefabs and this run placed none of \
             them, and no mesh stage contributed a chunk — a height half that raises nothing is \
             indistinguishable from one that did not run",
            library.prefabs()
        ));
    }
    Ok(heights)
}
