//! `PlaceDecorWhiteNoise.Process` — the same per-site work as [`crate::stages::decor::uniform`], scattered
//! over uniformly random positions instead of a grid.
//!
//! Four instances in the corpus: 'Rock Formations' and 'Rock Formations Arctic' on
//! `decor/v3_rock_formations_large`, 'Medium Rock Formations' on `decor/v3_rock_formations` and
//! 'Icebergs' on `decor/iceberg`.
//!
//! What differs from the uniform placer, and only this:
//!
//! - The site count is `Mathf.RoundToInt(ObjectDensity * size.x * size.z * 1E-06f)` — one
//!   expression, so it evaluates wide and rounds once, banker's, inside `RoundToInt`. At size 4500
//!   `ObjectDensity = 1250` lands on exactly 25312.5 and ties to **25312**, which is the one place
//!   the rounding mode is observable.
//! - The two position draws are `Range(min, max)` over the whole world rather than a dither around
//!   a grid cell, so there is no `ObjectDithering` field and no float accumulator to reproduce.
//!
//! Everything after that is identical, including the draw budget: two `Range`, one `Value` and one
//! `GetRandom` per site, all consumed *before* the pivot test, so the stream advances by four
//! however the site is decided. `ApplyDecorComponents` draws from a position-derived seed
//! ([`crate::prefab::decor_component`]) and cannot shift it.
//!
//! `ApplyWaterChecks` and `ApplyEnvironmentVolumeChecks` are constant passes: all 20 prefabs across
//! the three folders carry empty arrays for both, and `has_unported_rules` stops the run rather than
//! skipping if that ever changes.

use crate::terrain::context::Context;
use crate::formats::json::Value;
use crate::stagekit::placer::{self, Counters, Placed, Prefab};
use crate::math::seed;
use crate::unity::slerp;
use crate::prefab::spawnfilter::SpawnFilter;
use crate::prefab::terrainanchor::{self, AnchorMode};
use crate::unity::v3;
use crate::{prefab::decor_component, prefab::terrain_checks};

use crate::stagekit::{StageCtx, StageOut};

mod score;
use score::score_placements;

/// The stage's own scene fields.
pub(crate) struct Instance {
    pub(crate) filter: SpawnFilter,
    pub(crate) object_density: f32,
    pub(crate) anchor_mode: AnchorMode,
    pub(crate) filter_mode: i32,
}

pub(crate) struct Output {
    pub(crate) placed: Vec<Placed>,
    pub(crate) counters: Counters,
    /// The stage seed after the walk. `Process` takes it by value so the game never reads this, but
    /// it pins the draw count and so is the cheapest check that the walk visited the right sites.
    pub(crate) seed_out: u32,
}

/// `context` is taken mutably because a placement rewrites the maps that later sites read — every
/// prefab in these three folders carries `TerrainModifier`s, so this is not optional. See
/// [`crate::prefab::terrainmodifier`] and the `PlaceDecorUniform` header for what skipping it costs.
#[allow(clippy::too_many_arguments)]
pub(crate) fn place(
    context: &mut Context,
    slerp: slerp::Model,
    wide_normals: bool,
    instance: &Instance,
    prefabs: &[Prefab],
    // Build 288's `TerrainFootprint` per prefab, empty before that build — see
    // `crate::stagekit::placer::footprints`.
    footprints: &[Option<crate::prefab::terrainfootprint::Footprint>],
    mut seed: u32,
    world_seed: u32,
) -> Result<Output, String> {
    let mut out = Output { placed: Vec::new(), counters: Counters::default(), seed_out: seed };
    if prefabs.is_empty() {
        return Ok(out);
    }
    placer::require_ported(prefabs)?;

    let terrain = &context.terrain;
    let (x0, z0) = (terrain.position.x, terrain.position.z);
    let x1 = placer::narrow(x0, terrain.extent.x);
    let z1 = placer::narrow(z0, terrain.extent.z);

    let count = placer::site_count(instance.object_density, terrain.extent.x, terrain.extent.z);

    for _ in 0..count {
        out.counters.sites += 1;
        let sampler = context.sampler(slerp, wide_normals);

        let x = seed::range_f32(&mut seed, x0, x1);
        let z = seed::range_f32(&mut seed, z0, z1);
        let norm_x = sampler.normalize_x(x);
        let norm_z = sampler.normalize_z(z);
        let roll = seed::value(&mut seed);
        let index = seed::range_i32(&mut seed, 0, prefabs.len() as i32) as usize;

        if instance.filter_mode & placer::PIVOT_POINT != 0 {
            let factor = instance.filter.factor(&sampler, norm_x, norm_z, true, 0.0);
            if placer::pivot_rejects(factor, roll) {
                continue;
            }
        }
        let counters = &mut out.counters;
        counters.apply_decor += 1;
        counters.apply_terrain_filters += 1;
        let prefab = &prefabs[index];
        let height = sampler.get_height_norm(norm_x, norm_z);
        let mut pos = v3(x, height, z);
        let mut rot = prefab.local_rotation;
        let mut scale = prefab.local_scale;
        let mut trace = decor_component::no_trace();
        decor_component::apply(&prefab.decor, &sampler, world_seed, &mut pos, &mut rot, &mut scale, &mut trace);

        // The three-argument overload: no global filter, exactly as in `PlaceDecorUniform`.
        if !terrain_checks::apply_terrain_filters(&prefab.terrain_filters, &sampler, pos, rot, scale, None) {
            continue;
        }
        counters.apply_terrain_anchors += 1;

        let anchor_filter =
            (instance.filter_mode & placer::TERRAIN_ANCHOR_POINTS != 0).then_some(&instance.filter);
        if !terrainanchor::apply_mode(
            &prefab.terrain_anchors,
            &sampler,
            anchor_filter,
            instance.anchor_mode,
            &mut pos,
            rot,
            scale,
        ) {
            continue;
        }
        counters.apply_terrain_checks += 1;

        let check_filter =
            (instance.filter_mode & placer::TERRAIN_CHECK_POINTS != 0).then_some(&instance.filter);
        if !terrain_checks::apply_terrain_checks(
            &prefab.terrain_checks,
            &sampler,
            pos,
            rot,
            scale,
            check_filter,
        ) {
            continue;
        }

        // Build 288's gate — the last conjunct of the same `if` in the C#, so a failure is just
        // another rejected site and the next one must read unmodified maps.
        let footprint = footprints.get(index).and_then(Option::as_ref);
        if let Some(footprint) = footprint {
            let map = crate::prefab::terrainfootprint::HeightMap {
                terrain: &context.terrain,
                height: &context.height,
            };
            if !footprint.check(&map, pos, rot, scale) {
                continue;
            }
        }

        counters.placed += 1;
        out.placed.push(Placed { prefab: index, pos, rot, scale });

        drop(sampler);
        // Ahead of the modifiers: `FillTerrainFootprint` returns before `World.AddPrefab` is called.
        if let Some(footprint) = footprint {
            footprint.fill(&context.terrain, &mut context.height, pos, rot, scale);
        }
        placer::spawn_prefab(context, &prefab.modifiers, pos, rot, scale);
    }

    out.seed_out = seed;
    Ok(out)
}

/// The registry entry: rebuild the stage's inputs from the trace, replay it over the `-in`
/// boundary, and claim the four maps its `TerrainModifier`s can reach.
///
/// All four are claimed on every instance even though no instance writes all four — `iceberg` has
/// no `TerrainHeightSet` and `v3_rock_formations` carries only `TerrainTopologyAdd`. Claiming a map
/// the stage left alone is still a real check: it asserts the port did not write one either.
pub(crate) fn run(ctx: &StageCtx) -> Result<StageOut, String> {
    let fields = ctx.fields;
    let number =
        |name: &str, fallback: f32| fields.get(name).and_then(Value::f32).unwrap_or(fallback);

    let instance = Instance {
        filter: crate::prefab::spawnfilter::read(fields.get("Filter"))?,
        object_density: number("ObjectDensity", 100.0),
        anchor_mode: AnchorMode::parse(fields.get("AnchorMode").and_then(Value::string))?,
        filter_mode: placer::try_filter_mode(fields.get("FilterMode"))?,
    };

    let Some(decor) = placer::Decor::load(ctx)? else { return Ok(crate::stagekit::unchanged(ctx)) };
    decor.print_header(ctx, format_args!("density {}, anchor {:?}", instance.object_density, instance.anchor_mode));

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
    )?;
    // The funnel, not just the outcome. Three of the four instances place nothing at size 1000 and
    // leave every captured layer byte-identical, so the map diff there is vacuous — these five
    // numbers are the only thing that distinguishes a correct walk from a port that returned its
    // input. Score them by hand against `placer-counters.json` in a `-Placers` capture; most traces
    // carry no counters, so this prints rather than asserts.
    let c = &out.counters;
    crate::say!(
        "  funnel  sites {} / decor {} / filters {} / anchors {} / checks {} / placed {}",
        c.sites,
        c.apply_decor,
        c.apply_terrain_filters,
        c.apply_terrain_anchors,
        c.apply_terrain_checks,
        c.placed,
    );
    score_placements(ctx.trace, &decor.folder, &decor.prefabs, &out.placed);

    Ok(decor.claim(context, &out.placed))
}

// `site_count`, `filter_mode`, `sibling_dump` and `load_prefabs` — and their tests —
// live in [`crate::stagekit::placer::rules`].
