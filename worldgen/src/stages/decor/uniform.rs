//! `PlaceDecorUniform.Process` — a uniform grid scatter, one candidate orientation per site.
//!
//! The simplest of the four placers and the template for `PlaceCliffsUniform`, which is the same
//! walk with a multi-resolution outer loop and a 112-orientation search per site.
//!
//! **The RNG does not serialise the walk; the maps do.** Four draws come off the stage stream per
//! site — two `Range` for the dither, one `Value` for the filter roll, one inside `GetRandom` — and
//! all four happen *before* the `continue`, so the RNG state at site `k` is `seed₀ + 4k` whatever
//! the checks decide. What *is* sequential is the maps: `World.AddPrefab` applies the placed
//! prefab's `TerrainModifier`s immediately, and every later site reads the result. See
//! [`crate::prefab::terrainmodifier`] — skipping that over-places by orders of magnitude. So a row
//! is probed in parallel and re-probed after each placement; see [`probe`].
//!
//! What the C# does that is easy to miss:
//!
//! - The grid is walked with `float` accumulators (`num4 += ObjectDistance`), not by index. The
//!   accumulated rounding is part of the answer, so the walk is spelled the same way here.
//! - `ApplyDecorComponents` draws from a *position-derived* seed, not the stage stream
//!   ([`crate::prefab::decor_component`]), so it cannot shift the site walk.
//! - `ApplyTerrainFilters` is called with no global filter — the four-argument overload — while
//!   the anchors and checks take one, gated on their own `FilterMode` bit.
//! - The accept chain ends in `IsValidLocation(pos, rot, scale)`, a `protected virtual` on this
//!   class whose base body is `return true`. `PlaceJungleVines` derives from `PlaceDecorUniform`
//!   and overrides only `Process` (a `server.spawnVineTrees` ConVar gate). `PlaceWaterTreatmentPipes`
//!   derives from it on build 287 only, overriding `Process` (skip unless a water treatment plant
//!   exists) and `IsValidLocation`; on 25129933 it derives from `PlaceDecorRoadside`. The
//!   `is_valid` parameter of [`run_with`] is the override point — see [`crate::stages::water_treatment_pipes`].

use crate::terrain::context::Context;
use crate::prefab::envvolume;
use crate::runtime::par::Par;
use crate::stagekit::placer::{self, Counters, Placed, Prefab};
use crate::unity::slerp;
use crate::prefab::spawnfilter::SpawnFilter;
use crate::prefab::terrainanchor::AnchorMode;
use crate::formats::json::Value;
use crate::unity::Vec3;

use crate::stagekit::{StageCtx, StageOut};

mod confirm;
mod draw;
mod probe;
use confirm::confirm;
use draw::Grid;
use probe::Probing;

/// The stage's own scene fields.
pub(crate) struct Instance {
    pub(crate) filter: SpawnFilter,
    pub(crate) object_distance: f32,
    pub(crate) object_dithering: f32,
    pub(crate) anchor_mode: AnchorMode,
    pub(crate) filter_mode: i32,
}

pub(crate) struct Output {
    pub(crate) placed: Vec<Placed>,
    pub(crate) counters: Counters,
    /// The stage seed after the walk. `Process` takes the seed by value so the game never reads
    /// this, but it pins the draw count exactly and so is the cheapest check that the walk visited
    /// the right number of sites.
    pub(crate) seed_out: u32,
}

use crate::stagekit::placer::narrow;

/// `context` is taken mutably because a placement rewrites the maps that later sites read — see the
/// module header. The sampler is rebuilt per site rather than held, which is what lets the write
/// happen at all; it is eight pointer copies and does not show up in the profile.
///
/// `is_valid` is `IsValidLocation`; pass `&|_| true` for the base class.
///
/// `scene` is the environment-volume set `ApplyEnvironmentVolumeChecks` queries — `None` when the
/// trace carries no `env_volumes.json`, which is only legal if no prefab in the folder has a check.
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
    is_valid: &dyn Fn(Vec3) -> bool,
    scene: Option<&envvolume::Scene>,
    par: Par,
) -> Result<Output, String> {
    let mut out = Output { placed: Vec::new(), counters: Counters::default(), seed_out: seed };
    if prefabs.is_empty() {
        return Ok(out);
    }
    placer::require_ported(prefabs)?;
    placer::require_scene(prefabs, scene)?;

    let x0 = context.terrain.position.x;
    let z0 = context.terrain.position.z;
    let x1 = narrow(x0, context.terrain.extent.x);
    let z1 = narrow(z0, context.terrain.extent.z);

    let mut grid =
        Grid::new((x0, x1), (z0, z1), instance.object_distance, instance.object_dithering, prefabs.len());
    let mut sites = Vec::with_capacity(BATCH);
    loop {
        // Every draw reads no map, so rows are drawn ahead — four per site, whatever happens next —
        // until a batch is big enough to be worth a fan-out. See `draw`.
        grid.draw_next_batch(&context.terrain, par, &mut seed, &mut sites);
        if sites.is_empty() {
            break;
        }
        out.counters.sites += sites.len() as u64;

        // Probed against the maps as they stand and re-probed after each placement, so every probe
        // is of the maps the serial walk would read — see `probe`.
        // A placement throws away every probe past it, so the window tracks how far apart
        // placements have been: about twice the last gap, doubling while nothing places.
        let (mut from, mut window) = (0, BATCH);
        while from < sites.len() {
            let to = (from + window).min(sites.len());
            let probing = Probing { context: &*context, slerp, wide_normals, instance, prefabs, world_seed };
            let probes = probing.probe(par, &sites[from..to]);
            let mut winner = None;
            for (k, (site, probe)) in sites[from..to].iter().zip(&probes).enumerate() {
                if let Some(pose) = confirm(&*context, site, probe, prefabs, footprints, is_valid, scene, &mut out.counters)? {
                    winner = Some((k, site.index, pose));
                    break;
                }
            }
            let Some((k, index, (pos, rot, scale))) = winner else {
                from = to;
                window = (window * 2).min(BATCH);
                continue;
            };
            from += k + 1;
            window = (2 * (k + 1)).clamp(MIN_WINDOW, BATCH);
            out.counters.placed += 1;
            out.placed.push(Placed { prefab: index, pos, rot, scale });

            // The sequential part. `World.AddPrefab` -> `SpawnPrefab` writes the maps here, before
            // the next site is evaluated. The fill goes first: `FillTerrainFootprint` returns before
            // `AddPrefab` is called, so the prefab's own modifiers see the raised ground.
            if let Some(footprint) = footprints.get(index).and_then(Option::as_ref) {
                footprint.fill(&context.terrain, &mut context.height, pos, rot, scale);
            }
            placer::spawn_prefab(context, &prefabs[index].modifiers, pos, rot, scale);
        }
    }

    out.seed_out = seed;
    Ok(out)
}

/// Sites drawn ahead per fan-out, and the smallest probe window — below a few hundred sites a
/// fan-out costs more than it saves.
const BATCH: usize = 32768;
const MIN_WINDOW: usize = 256;

/// The registry entry for the base class, whose `IsValidLocation` is `return true`.
pub(crate) fn run(ctx: &StageCtx) -> Result<StageOut, String> {
    run_with(ctx, &|_| true)
}

/// Rebuild the stage's inputs from the trace, replay it over the `-in` boundary with `is_valid` as
/// the subclass's `IsValidLocation`, and claim the four maps its `TerrainModifier`s can reach.
pub(crate) fn run_with(ctx: &StageCtx, is_valid: &dyn Fn(Vec3) -> bool) -> Result<StageOut, String> {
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
    // Only a prefab with an EnvironmentVolumeCheck reads the scene; loading it regardless refuses
    // stages whose own spawns grow the volume set (PlaceWaterTreatmentPipes @82).
    let scene = if decor.prefabs.iter().any(|p| !p.env_checks.is_empty()) { placer::scene(ctx)? } else { None };
    placer::require_scene(&decor.prefabs, scene.as_ref())?;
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
        is_valid,
        scene.as_ref(),
        ctx.par,
    )?;
    crate::say!("  {} sites, {} placed", out.counters.sites, out.counters.placed);

    Ok(decor.claim(context, &out.placed))
}

#[cfg(test)]
mod tests;
