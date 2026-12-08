//! Phases 2–8 of `run`: everything that reads the entry height map, ending in the spawn list.

use crate::prefab::envvolume::Scene;
use crate::stagekit::dungeon::{grid_dump, runfile};
use crate::stagekit::path::PathList;
use crate::stagekit::StageCtx;
use crate::terrain::context::Context;
use crate::terrain::sample::Sampler;
use crate::terrain::worldspacegrid::{Grid, Rounding};
use crate::unity::quat::IDENTITY;
use crate::unity::slerp;
use crate::unity::Vec3;

use std::collections::HashMap;

use super::blockers::Blockers;
use super::inputs::{Folders, Scenes, Settings};
use super::lattice::Lattice;
use super::{cells, links, paths, predicates, replace, spawn};
use super::{Link, ONE, PLACEHOLDER_LINK, TYPE_DESCENT};

#[derive(Clone, Copy)]
pub(super) struct Inputs<'a> {
    pub(super) settings: &'a Settings,
    pub(super) prefabs: &'a [grid_dump::Prefab],
    pub(super) record: &'a runfile::Run,
    pub(super) rails: &'a [PathList],
    pub(super) scenes: &'a Scenes,
    pub(super) monuments: &'a [Vec3],
}

pub(super) fn place_and_report_spawns(
    ctx: &StageCtx,
    context: &Context,
    inputs: &Inputs,
    folders: &mut Folders,
) -> Result<Vec<spawn::Spawn>, String> {
    let Inputs { settings, prefabs, record, rails, scenes, monuments } = *inputs;
    let mut seed = ctx.seed;
    // `TerrainMeta.Size.x` — the world size in metres, exactly representable at every live size.
    let grid = Grid::new(ctx.terrain.size as f32, settings.cell_size, Rounding::Down);

    let sampler = context.sampler(slerp::Model::default(), true);
    let mut lattice = Lattice::new(grid, prefabs, monuments);
    let blockers = Blockers::mark_and_close(&mut lattice, &record.blockers, &record.entrances);
    let placed = ctx.profile.time("grid: place stations", || {
        cells::place_stations(
            &mut lattice,
            &blockers,
            &record.entrances,
            &settings.connection_type,
            &mut folders.stations,
            monuments,
            &mut seed,
        )
    });
    ctx.profile.time("grid: connect", || paths::connect_all(&mut lattice));
    ctx.profile.time("grid: hash segments", || paths::hash_segments(&mut lattice));
    ctx.profile.time("grid: fill cells", || {
        cells::fill_cells(&mut lattice, &mut folders.tunnels, &mut seed)
    });

    let offset = ctx.profile.time("grid: descend", || {
        cells::descend(&lattice, |prefab, at| {
            predicates::is_valid_prefab_placement(
                &sampler,
                &scenes.descent,
                &prefab.env_volumes,
                settings.link_transition,
                at,
                IDENTITY,
                ONE,
                TYPE_DESCENT,
            )
        })
    })?;

    let mut chains: Vec<Link> = placed
        .iter()
        .map(|&(entrance, station, (x, y))| {
            Link::new(&record.entrances[entrance], &prefabs[station], grid, x, y)
        })
        .collect();
    for chain in &mut chains {
        chain.upwards.origin.position = chain.upwards.origin.position + offset;
    }
    let components: Vec<grid_dump::GridLink> =
        prefabs.iter().map(|p| p.link.unwrap_or(PLACEHOLDER_LINK)).collect();
    ctx.profile.time("grid: grow links", || {
        for chain in &mut chains {
            links::grow(
                chain,
                &folders.link_order,
                &components,
                &mut seed,
                settings.link_radius,
                settings.link_transition,
            );
        }
    });

    // Phase 7, between the link chains and the spawn loops, and only where rails exist.
    if !rails.is_empty() {
        replace_for_rails_and_report(
            ctx, inputs, &mut lattice, &blockers, &chains, &folders.upwards, offset, &sampler,
            &mut seed,
        )?;
    }

    crate::say!(
        "  {} station(s), {} cell(s), {} link segment(s), offset y {}",
        placed.len(),
        lattice.cells.iter().filter(|c| c.is_some()).count(),
        chains.iter().map(|c| c.downwards.segments.len() + c.upwards.segments.len()).sum::<usize>(),
        offset.y,
    );
    Ok(ctx.profile.time("grid: spawn", || {
        spawn::collect(&lattice, &chains, offset, &mut folders.transitions, &mut seed)
    }))
}

#[allow(clippy::too_many_arguments)]
fn replace_for_rails_and_report(
    ctx: &StageCtx,
    inputs: &Inputs,
    lattice: &mut Lattice,
    blockers: &Blockers,
    chains: &[Link],
    upwards: &[usize],
    offset: Vec3,
    sampler: &Sampler,
    seed: &mut u32,
) -> Result<(), String> {
    let Inputs { settings, prefabs, rails, scenes, .. } = *inputs;
    let connects = if blockers.is_empty() {
        HashMap::new()
    } else {
        upward_connects(ctx, prefabs, upwards)?
    };
    let grid = lattice.grid;
    let ramp_crosses_blocker = |r: &replace::Replacement| {
        !blockers.is_empty()
            && blockers.ramp_crosses(grid, r.grid, connects.get(&r.prefab).map_or(&[], Vec::as_slice))
    };
    // The capture's dated scene where there is one; otherwise derived, because phase 7's set
    // is exactly the entry scene plus the segments the loop above has just spawned —
    // `GenerateDungeonGrid.cs` puts the chain `AddPrefab`s at 740/744, the rails block at
    // 747 and the cells at 810 onwards, so nothing else has been added yet. Deriving it is
    // what lets a trace-free run reach this stage at all.
    let derived;
    let scene = match scenes.replacement.as_ref() {
        Some(scene) => scene,
        None => {
            derived = derive_replacement_scene_warning_if_short(ctx, scenes, prefabs, chains)?;
            &derived
        }
    };
    let made = ctx.profile.time("grid: rail replacement", || {
        replace::replace_for_rails(
            lattice, upwards, rails, offset, sampler, scene, settings.link_transition, seed,
            ramp_crosses_blocker,
        )
    })?;
    for r in &made {
        crate::say!(
            "  rail replacement at {:?}: {}, {} m",
            r.grid,
            spawn::name(prefabs, &spawn::Spawn {
                prefab: r.prefab,
                position: r.world_position,
                rotation: IDENTITY,
                scale: ONE,
            }),
            r.distance,
        );
    }
    Ok(())
}

/// `prefab.Object.GetComponentsInChildren<TerrainPathConnect>(true)` positions for each upwards
/// prefab, in prefab space — from the connects bake, whose `local` is composed from the prefab root.
fn upward_connects(
    ctx: &StageCtx,
    prefabs: &[grid_dump::Prefab],
    upwards: &[usize],
) -> Result<HashMap<usize, Vec<Vec3>>, String> {
    let library = crate::stagekit::dungeon::bake::open(&ctx.inputs.bakes)
        .map_err(|e| format!("a DungeonGridBlocker is present, so RampCrossesBlocker needs the upwards connects: {e}"))?;
    upwards
        .iter()
        .map(|&index| {
            let name = &prefabs[index].name;
            if !library.covers(name) {
                return Err(format!("{name} is not in the connects bake — RampCrossesBlocker cannot be answered"));
            }
            let at = library
                .connects(name)
                .iter()
                .map(|c| crate::unity::matrix::decompose(&c.local).0)
                .collect();
            Ok((index, at))
        })
        .collect()
}

fn derive_replacement_scene_warning_if_short(
    ctx: &StageCtx,
    scenes: &Scenes,
    prefabs: &[grid_dump::Prefab],
    chains: &[Link],
) -> Result<Scene, String> {
    let segments: Vec<(String, Vec3, crate::unity::quat::Quat, Vec3)> = chains
        .iter()
        .flat_map(|chain| [&chain.downwards, &chain.upwards])
        .flat_map(|side| side.segments.iter())
        .filter_map(|segment| {
            let prefab = segment.prefab?;
            Some((
                prefabs[prefab].name.clone(),
                segment.position,
                segment.rotation,
                segment.scale,
            ))
        })
        .collect();
    let entry = crate::stagekit::placer::scene_from_ctx(ctx)
        .map_err(|why| format!("{}: {why}", scenes.why_no_replacement))?;
    let derived = crate::stagekit::placer::scene_from_ctx_and(ctx, &segments)
        .map_err(|why| format!("{}: {why}", scenes.why_no_replacement))?;
    // Tripwire: fires only if a library lacks the link prefabs, which would silently
    // hand phase 7 the entry scene — and a short scene turns rejections into
    // acceptances. eprintln, not `degraded::note`: `generate` never surfaces those.
    if derived.volumes.len() == entry.volumes.len() && !segments.is_empty() {
        crate::say_err!(
            "  phase 7: SHORT — {} link segments contributed 0 volumes, so the \
             query ran against the stage's ENTRY scene. At 4500/1337 they are \
             worth 244, the capture's whole (49, \"check\") delta, so this library \
             is missing the link-* prefabs and the gate will accept what the game \
             rejects.",
            segments.len()
        );
    }
    Ok(derived)
}
