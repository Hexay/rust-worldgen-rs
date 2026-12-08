use super::{place, Instance, Mode};
use crate::formats::json::Value;
use crate::stagekit::placer;
use crate::unity::slerp;
use crate::stagekit::{StageCtx, StageOut};
use crate::prefab::terrainanchor::AnchorMode;

/// The registry entry: rebuild the stage's inputs from the trace, replay it over the `-in`
/// boundary, and claim the four maps its `TerrainModifier`s can reach.
pub(crate) fn run(ctx: &StageCtx) -> Result<StageOut, String> {
    let fields = ctx.fields;
    let number =
        |name: &str, fallback: f32| fields.get(name).and_then(Value::f32).unwrap_or(fallback);

    let instance = Instance {
        filter: crate::prefab::spawnfilter::read(fields.get("Filter"))?,
        object_distance: number("ObjectDistance", 10.0),
        object_dithering: number("ObjectDithering", 5.0),
        anchor_mode: AnchorMode::parse(fields.get("AnchorMode").and_then(Value::string))?,
        filter_mode: placer::try_filter_mode(fields.get("FilterMode"))?,
    };

    let Some(decor) = placer::Decor::load(ctx)? else { return Ok(crate::stagekit::unchanged(ctx)) };
    decor.print_header(ctx, format_args!(
        "distance {} dither {}, anchor {:?}",
        instance.object_distance, instance.object_dithering, instance.anchor_mode,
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
        // One thread gains nothing from running searches ahead and still pays for the wasted ones.
        if ctx.par.threads() == 1 { Mode::Serial } else { Mode::Speculative(ctx.par) },
    )?;
    // The funnel and not just the endpoints: the two instances of this stage differ 6.7x in cost
    // per site, which only the middle of the walk can explain. Same shape the decor placers print.
    let c = &out.counters;
    crate::say!(
        "  {} sites, {} placed, {} BubbleSort calls skipped on unchanged keys",
        c.sites, c.placed, out.sorts_skipped,
    );
    crate::say!(
        "  funnel  sites {} / decor {} / filters {} / anchors {} / checks {} / placed {}",
        c.sites, c.apply_decor, c.apply_terrain_filters, c.apply_terrain_anchors,
        c.apply_terrain_checks, c.placed,
    );
    if ctx.profile.enabled() {
        let s = &out.speculation;
        match &out.speculated {
            Ok(()) => crate::say!(
                "  speculation  past pivot {} / stale recomputes {} / missing {} / wasted {}",
                s.past_pivot, s.stale, s.missing, s.wasted,
            ),
            Err(why) => crate::say!("  speculation off: {why}"),
        }
    }

    Ok(decor.claim(context, &out.placed))
}
