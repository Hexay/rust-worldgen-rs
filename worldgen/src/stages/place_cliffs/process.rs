use super::{Instance, Output, MAX_SCALE_ATTEMPTS, MIN_SCALE_DELTA};
use crate::terrain::context::Context;
use crate::prefab::envvolume;
use crate::prefab::terrain_checks;
use crate::unity::lookrotation;
use crate::stagekit::placer::{self, Counters, Placed, Prefab};
use crate::math::seed;
use crate::unity::slerp;
use crate::prefab::terrainanchor;
use crate::unity::{self, v3};

use crate::stages::place_cliffs::cliff_chain;

/// `sockets` partitions `prefabs` the way `Process` does: darts draw from prefabs with both sockets.
fn with_both_sockets(prefabs: &[Prefab]) -> Vec<usize> {
    (0..prefabs.len())
        .filter(|&i| prefabs[i].socket_male.is_some() && prefabs[i].socket_female.is_some())
        .collect()
}

/// `array3` and `array4` — the two chain pools. `PlaceMale` draws from the male-socketed prefabs,
/// `PlaceFemale` from the female-socketed ones, and both are supersets of the dart pool.
fn with_socket(prefabs: &[Prefab], socket: cliff_chain::Socket) -> Vec<usize> {
    (0..prefabs.len())
        .filter(|&i| match socket {
            cliff_chain::Socket::Male => prefabs[i].socket_male.is_some(),
            cliff_chain::Socket::Female => prefabs[i].socket_female.is_some(),
        })
        .collect()
}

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
    scene: Option<&envvolume::Scene>,
) -> Result<Output, String> {
    let mut out =
        Output {
            placed: Vec::new(),
            counters: Counters::default(),
            seed_out: seed,
            retries: 0,
            past_pivot: 0,
            past_height: 0,
            past_slope: 0,
        };
    let darts = with_both_sockets(prefabs);
    if prefabs.is_empty() || darts.is_empty() {
        return Ok(out);
    }
    if let Some(prefab) = prefabs.iter().find(|p| p.has_place_cliff_parameters) {
        return Err(format!(
            "{}: carries PlaceCliffParameters, which overrides the stage limits and is not ported",
            prefab.name
        ));
    }
    // `prefab == parentPrefab` in the chain is reference equality; the port compares ids, which is
    // only the same relation while ids are unique in the loaded array.
    for (at, prefab) in prefabs.iter().enumerate() {
        if prefabs[..at].iter().any(|earlier| earlier.id == prefab.id) {
            return Err(format!(
                "{}: loaded twice, so the socket chain's `prefab == parentPrefab` cannot be \
                 decided by id",
                prefab.name
            ));
        }
    }
    // The chain search below still panics on a check with no scene; this is what makes that unreachable.
    placer::require_scene(prefabs, scene)?;
    let males = with_socket(prefabs, cliff_chain::Socket::Male);
    let females = with_socket(prefabs, cliff_chain::Socket::Female);
    if males.is_empty() || females.is_empty() {
        return Ok(out);
    }

    let terrain = &context.terrain;
    let (x0, z0) = (terrain.position.x, terrain.position.z);
    let x1 = placer::narrow(x0, terrain.extent.x);
    let z1 = placer::narrow(z0, terrain.extent.z);

    // `Mathf.RoundToInt(size.x * size.z * 0.001f * RetryMultiplier)` — one expression, so it
    // evaluates wide and rounds once, banker's, inside RoundToInt.
    let budget = unity::round_to_int(
        (terrain.extent.x as f64
            * terrain.extent.z as f64
            * 0.001f32 as f64
            * instance.retry_multiplier as f64) as f32,
    );

    let mut i = 0;
    while i < budget {
        i += 1;
        out.retries += 1;
        out.counters.sites += 1;
        let sampler = context.sampler(slerp, wide_normals);

        let x = seed::range_f32(&mut seed, x0, x1);
        let z = seed::range_f32(&mut seed, z0, z1);
        let norm_x = sampler.normalize_x(x);
        let norm_z = sampler.normalize_z(z);
        let roll = seed::value(&mut seed);
        // `ArrayEx.GetRandom(array2, ref seed)` — drawn before the pivot test, so the stream
        // advances by four however the dart is decided.
        let index = darts[seed::range_i32(&mut seed, 0, darts.len() as i32) as usize];
        let prefab = &prefabs[index];

        if instance.filter_mode_initial & placer::PIVOT_POINT != 0 {
            let factor = instance.filter.factor(&sampler, norm_x, norm_z, true, 0.0);
            if placer::pivot_rejects(factor, roll) {
                continue;
            }
        }
        out.past_pivot += 1;

        let height = sampler.get_height_norm(norm_x, norm_z);
        if height < instance.min_terrain_height as f32 || height > instance.max_terrain_height as f32
        {
            continue;
        }
        out.past_height += 1;
        let normal = sampler.get_normal_norm(norm_x, norm_z);
        if unity::UP.angle(normal) < instance.cutoff_slope_initial as f32 {
            continue;
        }
        out.past_slope += 1;

        let at = v3(x, height, z);
        let facing = lookrotation::look_rotation_forced_up(normal, unity::UP);
        // `Mathf.Max` on two floats, and the quotient is an argument expression so it narrows once.
        let step = unity::max(
            ((instance.max_cliff_scale as f64 - instance.min_cliff_scale as f64)
                / MAX_SCALE_ATTEMPTS as f64) as f32,
            MIN_SCALE_DELTA,
        );

        let mut ladder = instance.max_cliff_scale;
        while ladder >= instance.min_cliff_scale {
            let mut pos = at;
            let mut rot = facing.mul(prefab.local_rotation);
            let mut scale = prefab.local_scale * ladder;
            let mut trace = crate::prefab::decor_component::no_trace();
            out.counters.apply_decor += 1;
            crate::prefab::decor_component::apply(
                &prefab.decor, &sampler, world_seed, &mut pos, &mut rot, &mut scale, &mut trace,
            );

            out.counters.apply_terrain_filters += 1;
            if terrain_checks::apply_terrain_filters(&prefab.terrain_filters, &sampler, pos, rot, scale, None)
            {
                let anchor_filter = (instance.filter_mode_initial & placer::TERRAIN_ANCHOR_POINTS
                    != 0)
                    .then_some(&instance.filter);
                out.counters.apply_terrain_anchors += 1;
                let anchored = terrainanchor::apply_mode(
                    &prefab.terrain_anchors,
                    &sampler,
                    anchor_filter,
                    instance.anchor_mode_initial,
                    &mut pos,
                    rot,
                    scale,
                );
                if anchored
                    && pos.y >= instance.min_cliff_height as f32
                    && pos.y <= instance.max_cliff_height as f32
                {
                    let check_filter = (instance.filter_mode_initial
                        & placer::TERRAIN_CHECK_POINTS
                        != 0)
                        .then_some(&instance.filter);
                    out.counters.apply_terrain_checks += 1;
                    if terrain_checks::apply_terrain_checks(
                        &prefab.terrain_checks, &sampler, pos, rot, scale, check_filter,
                    ) {
                        // ApplyWaterChecks is a constant pass — no decor prefab carries one.
                        out.counters.apply_env_volume_checks += 1;
                        let passed = match scene {
                            Some(scene) => envvolume::apply(&prefab.env_checks, scene, pos, rot, scale)
                                .map_err(|m| format!("{}: {m}", prefab.name))?,
                            None => true,
                        };
                        // Build 288's gate, the last conjunct of the same `if` — so it runs BEFORE
                        // `PlaceMale`/`PlaceFemale`, and a rejected parent builds no chain at all.
                        let footprint = footprints.get(index).and_then(Option::as_ref);
                        let passed = passed
                            && footprint.is_none_or(|footprint| {
                                let map = crate::prefab::terrainfootprint::HeightMap {
                                    terrain: &context.terrain,
                                    height: &context.height,
                                };
                                footprint.check(&map, pos, rot, scale)
                            });
                        if passed {
                            // Both chains are built BEFORE the parent is added, so every gate
                            // inside them reads the maps as they stood before the parent's own
                            // TerrainModifiers ran. `PlaceMale` attaches to the parent's female
                            // socket and consumes the candidate's male one, and vice versa — see
                            // `cliff_chain`.
                            let chain_ctx = cliff_chain::Ctx {
                                sampler: &sampler,
                                filter: &instance.filter,
                                repeat: &instance.repeat,
                                world_seed,
                                scene,
                                searched: Default::default(),
                            };
                            let male = cliff_chain::place(
                                &chain_ctx, prefabs, &males, &mut seed, index, pos, rot, scale, 0,
                                0, 0, cliff_chain::Socket::Female,
                            );
                            let female = cliff_chain::place(
                                &chain_ctx, prefabs, &females, &mut seed, index, pos, rot, scale, 0,
                                0, 0, cliff_chain::Socket::Male,
                            );
                            let chained: Vec<_> = cliff_chain::links(male.as_ref())
                                .into_iter()
                                .chain(cliff_chain::links(female.as_ref()))
                                .collect();

                            // The sequential part, and the parent goes first even though its chains
                            // were computed first.
                            drop(sampler);
                            out.counters.placed += 1;
                            out.placed.push(Placed { prefab: index, pos, rot, scale });
                            // The parent's fill lands after both chains were COMPUTED and before its
                            // own `AddPrefab`, which is where the C# puts it — so the chains' gates
                            // read unraised ground and the parent's modifiers read raised.
                            if let Some(footprint) = footprint {
                                footprint.fill(
                                    &context.terrain, &mut context.height, pos, rot, scale,
                                );
                            }
                            placer::spawn_prefab(context, &prefabs[index].modifiers, pos, rot, scale);
                            for (link, pos, rot, scale) in chained {
                                out.counters.placed += 1;
                                out.placed.push(Placed { prefab: link, pos, rot, scale });
                                // Each link fills immediately before its own `AddPrefab`, so a
                                // chain's second rock sees the first one's raise.
                                if let Some(footprint) =
                                    footprints.get(link).and_then(Option::as_ref)
                                {
                                    footprint.fill(
                                        &context.terrain, &mut context.height, pos, rot, scale,
                                    );
                                }
                                placer::spawn_prefab(
                                    context,
                                    &prefabs[link].modifiers,
                                    pos,
                                    rot,
                                    scale,
                                );
                                // A chained cliff consumes a retry.
                                i += 1;
                            }
                            break;
                        }
                    }
                }
            }
            ladder = placer::narrow(ladder, -step);
        }
    }

    out.seed_out = seed;
    Ok(out)
}
