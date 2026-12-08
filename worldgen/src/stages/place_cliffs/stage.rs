use super::{place, Instance};
use crate::formats::json::Value;
use crate::stagekit::placer;
use crate::unity::slerp;
use crate::stages::place_cliffs::cliff_chain;
use crate::stagekit::{StageCtx, StageOut};
use crate::prefab::terrainanchor::AnchorMode;

/// The registry entry: rebuild the stage's inputs from the trace, replay it over the `-in`
/// boundary, and claim the four maps its `TerrainModifier`s can reach.
///
/// The height and scale bands are shared between the dart and the chain; only the slope, the
/// anchor mode and the filter mode have a `*Repeat` twin.
pub(crate) fn run(ctx: &StageCtx) -> Result<StageOut, String> {
    let fields = ctx.fields;
    let float = |name: &str, fallback: f32| fields.get(name).and_then(Value::f32).unwrap_or(fallback);
    let int = |name: &str, fallback: i32| {
        fields.get(name).and_then(Value::i64).map_or(fallback, |v| v as i32)
    };

    let instance = Instance {
        filter: crate::prefab::spawnfilter::read(fields.get("Filter"))?,
        retry_multiplier: int("RetryMultiplier", 1),
        cutoff_slope_initial: int("CutoffSlopeInitial", 10),
        min_terrain_height: int("MinTerrainHeight", 0),
        max_terrain_height: int("MaxTerrainHeight", 500),
        min_cliff_height: int("MinCliffHeight", 0),
        max_cliff_height: int("MaxCliffHeight", 500),
        min_cliff_scale: float("MinCliffScale", 1.0),
        max_cliff_scale: float("MaxCliffScale", 2.0),
        anchor_mode_initial: AnchorMode::parse(
            fields.get("AnchorModeInitial").and_then(Value::string),
        )?,
        filter_mode_initial: placer::try_filter_mode(fields.get("FilterModeInitial"))?,
        repeat: cliff_chain::Repeat {
            cutoff_slope: int("CutoffSlopeRepeat", 10),
            min_terrain_height: int("MinTerrainHeight", 0),
            max_terrain_height: int("MaxTerrainHeight", 500),
            min_cliff_height: int("MinCliffHeight", 0),
            max_cliff_height: int("MaxCliffHeight", 500),
            min_cliff_scale: float("MinCliffScale", 1.0),
            max_cliff_scale: float("MaxCliffScale", 2.0),
            anchor_mode: AnchorMode::parse(fields.get("AnchorModeRepeat").and_then(Value::string))?,
            filter_mode: placer::try_filter_mode(fields.get("FilterModeRepeat"))?,
            target_count: int("TargetCount", 8),
            target_length: int("TargetLength", 0),
        },
    };

    let Some(decor) = placer::Decor::load(ctx)? else { return Ok(crate::stagekit::unchanged(ctx)) };
    let scene = placer::scene(ctx)?;
    placer::require_scene(&decor.prefabs, scene.as_ref())?;
    decor.print_header(ctx, format_args!(
        "retry x{}, slope {}, terrain height {}..{}, scale {}..{}, anchor {:?}",
        instance.retry_multiplier,
        instance.cutoff_slope_initial,
        instance.min_terrain_height,
        instance.max_terrain_height,
        instance.min_cliff_scale,
        instance.max_cliff_scale,
        instance.anchor_mode_initial,
    ));

    let (footprints, mut context) = decor.footprints_and_boundary(ctx)?;
    let out = place(
        &mut context,
        slerp::Model::default(),
        true,
        &instance,
        &decor.prefabs,
        &footprints,
        ctx.seed,
        ctx.world_seed,
        scene.as_ref(),
    )?;
    crate::say!("  {} darts, {} placed", out.retries, out.counters.placed);
    // Arrivals, not survivors — the same instrument the other three placer classes print. `decor`
    // counts ladder rungs, so `decor / darts` is how deep the scale search actually goes.
    let c = &out.counters;
    crate::say!(
        "  funnel  darts {} / pivot {} / height {} / slope {} / decor {} / filters {} / \
         anchors {} / checks {} / placed {}",
        c.sites, out.past_pivot, out.past_height, out.past_slope, c.apply_decor,
        c.apply_terrain_filters, c.apply_terrain_anchors, c.apply_terrain_checks, c.placed,
    );

    Ok(decor.claim(context, &out.placed))
}
