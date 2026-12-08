//! `PlaceDecorValueNoise.Process` — [`crate::stages::decor::whitenoise`]'s scatter with a clustering mask.
//!
//! Four instances in the corpus: 'Arid Rock Formations' on `decor/v3_arid_rock_formations` and
//! 'Small Rock Formations {Arctic,Arid,Jungle}', all three of which load
//! `decor/v3_rock_formations_small` and differ only in `Filter`, `ObjectDensity` and `FilterMode`.
//! The fields are read per instance for exactly that reason.
//!
//! What differs from the white-noise placer, and only this:
//!
//! - Two `Range(-1e6, 1e6)` draws come off the stream **before** the site loop. They are the noise
//!   domain offsets, so getting them wrong does not shift the site walk — it silently moves every
//!   cluster.
//! - The pivot test is `factor <= 0f`, not `factor * factor < roll`. The roll is spent on the
//!   cluster test instead.
//! - The accept test is `(Offset + Turbulence(...)) * factor * factor >= roll`, and it runs
//!   whatever `FilterMode` says — the pivot bit gates only the `factor <= 0` reject.
//!
//! The draw budget is still four per site (`Range`, `Range`, `Value`, `GetRandom`) and all four are
//! consumed before either test, so the stream advances by four however the site is decided.
//! `Filter.GetFactor` and `Noise.Turbulence` draw nothing.
//!
//! **The accept test evaluates wide.** `(offset + turb) * factor * factor` is a chain of three
//! operations inside an `if`, so none of BIT-EXACT-METHOD's four narrowing points applies and it
//! stays in `double` until the comparison, as `PlaceDecorUniform`'s `factor * factor < num7` does
//! (see [`crate::stagekit::placer::pivot_rejects`]).
//!
//! `Noise.Turbulence` is `NativeNoise.turbulence_32` in `RustNative.dll` — fBm over `snoise2_32`,
//! x86-64 with no IL, so it is delegated exactly as the layout stages delegate `snoise1_32`
//! (docs/spec/NATIVE-READING.md's rule: read or call the native code, do not guess the algorithm).

use crate::terrain::context::Context;
use crate::formats::json::Value;
use crate::terrain::native::RustNative;
use crate::stagekit::placer::{self, Counters, Placed, Prefab};
use crate::math::seed;
use crate::unity::slerp;
use crate::prefab::spawnfilter::SpawnFilter;
use crate::prefab::terrainanchor::{self, AnchorMode};
use crate::unity::v3;
use crate::{prefab::decor_component, prefab::terrain_checks};

use crate::stagekit::{StageCtx, StageOut};

/// `NoiseParameters`, as the scene serialises it.
pub(crate) struct Cluster {
    pub(crate) octaves: i32,
    pub(crate) frequency: f32,
    pub(crate) amplitude: f32,
    pub(crate) offset: f32,
}

/// The stage's own scene fields.
pub(crate) struct Instance {
    pub(crate) filter: SpawnFilter,
    pub(crate) cluster: Cluster,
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

/// `context` is taken mutably because a placement rewrites the maps that later sites read — see the
/// `PlaceDecorUniform` header for what skipping the `TerrainModifier`s costs.
#[allow(clippy::too_many_arguments)]
pub(crate) fn place(
    context: &mut Context,
    native: &RustNative,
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

    let noise_x = seed::range_f32(&mut seed, -1e6, 1e6);
    let noise_z = seed::range_f32(&mut seed, -1e6, 1e6);
    let octaves = instance.cluster.octaves;
    let offset = instance.cluster.offset;
    // A store to a `float` local, so it narrows here; one f32 multiply either way.
    let frequency = instance.cluster.frequency * 0.01;
    let amplitude = instance.cluster.amplitude;

    for _ in 0..count {
        out.counters.sites += 1;
        let sampler = context.sampler(slerp, wide_normals);

        let x = seed::range_f32(&mut seed, x0, x1);
        let z = seed::range_f32(&mut seed, z0, z1);
        let norm_x = sampler.normalize_x(x);
        let norm_z = sampler.normalize_z(z);
        let roll = seed::value(&mut seed);
        let factor = instance.filter.factor(&sampler, norm_x, norm_z, true, 0.0);
        let index = seed::range_i32(&mut seed, 0, prefabs.len() as i32) as usize;

        if instance.filter_mode & placer::PIVOT_POINT != 0 && factor <= 0.0 {
            continue;
        }
        // The two sums narrow at the call — they are arguments to `float` parameters.
        // SAFETY: `turbulence` is `turbulence_32` as `RustNative::load` resolved it (signature: the
        // SAFETY note there); every argument is passed by value.
        let turbulence = unsafe {
            (native.turbulence)(
                noise_x + x,
                noise_z + z,
                octaves,
                frequency,
                amplitude,
                2.0,
                0.5,
            )
        };
        let cluster = (offset as f64 + turbulence as f64) * factor as f64 * factor as f64;
        if cluster < roll as f64 {
            continue;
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
/// boundary, and claim the four maps its `TerrainModifier`s can reach. Claiming a map the stage
/// left alone is still a real check — it asserts the port did not write one either.
pub(crate) fn run(ctx: &StageCtx) -> Result<StageOut, String> {
    let fields = ctx.fields;
    let number =
        |name: &str, fallback: f32| fields.get(name).and_then(Value::f32).unwrap_or(fallback);

    let cluster = fields.get("Cluster");
    let cluster_number = |name: &str, fallback: f32| {
        cluster.and_then(|c| c.get(name)).and_then(Value::f32).unwrap_or(fallback)
    };
    let instance = Instance {
        filter: crate::prefab::spawnfilter::read(fields.get("Filter"))?,
        cluster: Cluster {
            octaves: cluster
                .and_then(|c| c.get("Octaves"))
                .and_then(Value::i64)
                .unwrap_or(2) as i32,
            frequency: cluster_number("Frequency", 1.0),
            amplitude: cluster_number("Amplitude", 0.5),
            offset: cluster_number("Offset", 0.0),
        },
        object_density: number("ObjectDensity", 100.0),
        anchor_mode: AnchorMode::parse(fields.get("AnchorMode").and_then(Value::string))?,
        filter_mode: placer::try_filter_mode(fields.get("FilterMode"))?,
    };

    let Some(decor) = placer::Decor::load(ctx)? else { return Ok(crate::stagekit::unchanged(ctx)) };
    let native = RustNative::load(ctx.dll)?;
    let c = &instance.cluster;
    decor.print_header(ctx, format_args!(
        "density {}, cluster {}/{}/{}/{}, anchor {:?}",
        instance.object_density, c.octaves, c.frequency, c.amplitude, c.offset, instance.anchor_mode,
    ));

    let (footprints, mut context) = decor.footprints_and_boundary(ctx)?;
    let out = place(
        &mut context,
        &native,
        slerp::Model::default(),
        true,
        &instance,
        &decor.prefabs,
        &footprints,
        ctx.seed,
        ctx.world_seed,
    )?;
    crate::say!("  {} sites, {} placed", out.counters.sites, out.counters.placed);

    Ok(decor.claim(context, &out.placed))
}

// `site_count`, `filter_mode`, `sibling_dump` and `load_prefabs` live in
// [`crate::stagekit::placer::rules`].

#[cfg(test)]
mod tests;
