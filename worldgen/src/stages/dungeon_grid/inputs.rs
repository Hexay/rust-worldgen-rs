//! What `run` resolves before phase 1: the bake, the entrance check, the env-volume scenes.

use crate::formats::json::Value;
use crate::formats::runstate;
use crate::prefab::envvolume;
use crate::unity::Vec3;

use crate::stagekit::StageCtx;
use super::{descending, grid_dump, runfile, spawn};

pub(super) struct Settings {
    pub(super) connection_type: String,
    pub(super) cell_size: f32,
    pub(super) link_radius: f32,
    pub(super) link_transition: f32,
}

pub(super) fn settings(ctx: &StageCtx) -> Settings {
    let text = |key: &str, fallback: &str| {
        ctx.fields.get(key).and_then(Value::string).unwrap_or(fallback).to_string()
    };
    let number = |key: &str, fallback: f32| ctx.fields.get(key).and_then(Value::f32).unwrap_or(fallback);
    let connection_type = text("ConnectionType", "Tunnel");
    let (cell_size, link_radius, link_transition) =
        (number("CellSize", 216.0), number("LinkRadius", 3.0), number("LinkTransition", 9.0));
    Settings { connection_type, cell_size, link_radius, link_transition }
}

/// The prefab library and this world's run record, the latter derived where no capture carries one.
pub(super) fn load_rules_and_run(ctx: &StageCtx) -> Result<(Vec<grid_dump::Prefab>, runfile::Run), String> {
    // `gridLinkChild` and `gridVolume` postdate most of the dumps; without them phase 2 cannot run,
    // so a dump that lacks them is not a usable library — see `dump`'s module docs.
    let rules_path = ctx.profile.time("grid: locate dumps", || {
        runstate::asset_dump_where(ctx.trace, "dungeonrules.json", |path| {
            runstate::answers_with(path, "\"gridLinkChild\"")
        })
    })
    .map_err(blocked)?
    .join("dungeonrules.json");
    let located =
        ctx.profile.time("grid: locate run", || crate::prefab::dungeon::run::locate(ctx.trace, "GenerateDungeonGrid"));
    let prefabs = ctx.profile.time("grid: read rules", || grid_dump::read_rules(&rules_path))?;
    // Absence, not failure — the same key `monument_terrain` uses. `locate` errors only when no
    // capture of THIS world carries a dungeon.json, which is exactly the trace-free case; a
    // dungeon.json that exists and disagrees with itself still fails loudly through `read_run`.
    let record = match located {
        Ok(run_path) => {
            let record = runfile::read_run(&run_path)?;
            for note in check_entrances(ctx, &run_path, &record.entrances)? {
                crate::say!("  {note}");
            }
            record
        }
        Err(absent) => {
            let record = crate::stagekit::dungeon::bake::derive_run(ctx).map_err(|e| blocked(format!("{absent}\n    and the entrances could not be derived either: {e}")))?;
            crate::say!(
                "  entrances: {} derived from this run's spawns, no dungeon.json",
                record.entrances.len()
            );
            record
        }
    };
    Ok((prefabs, record))
}

/// The five `Prefab.Load` arrays as indices into the library.
pub(super) struct Folders {
    pub(super) tunnels: Vec<usize>,
    pub(super) stations: Vec<usize>,
    pub(super) upwards: Vec<usize>,
    pub(super) transitions: Vec<usize>,
    /// Already in `OrderByDescending(Priority)` order.
    pub(super) link_order: Vec<usize>,
}

pub(super) fn load_folders_and_sort_links(
    prefabs: &[grid_dump::Prefab],
    record: &runfile::Run,
) -> Result<Folders, String> {
    let tunnels = grid_dump::folder(prefabs, &record.tunnel_folder)?;
    let stations = grid_dump::folder(prefabs, &record.station_folder)?;
    let upwards = grid_dump::folder(prefabs, &record.upwards_folder)?;
    let transitions = grid_dump::folder(prefabs, &record.transition_folder)?;
    let mut link_order = grid_dump::folder(prefabs, &record.link_folder)?;
    for &index in &link_order {
        if prefabs[index].link.is_none() {
            return Err(format!(
                "{} is in {} but has no gridLink — Prefab<DungeonGridLink>.Component was not captured",
                prefabs[index].name, record.link_folder
            ));
        }
    }
    descending(&mut link_order, |i| prefabs[i].link.map_or(0, |l| l.priority));
    Ok(Folders { tunnels, stations, upwards, transitions, link_order })
}

/// `TerrainMeta.Path.Monuments`' positions: `landmarks.json` where captured, else this run's own
/// Monument spawns.
pub(super) fn monument_positions(ctx: &StageCtx) -> Result<Vec<Vec3>, String> {
    // Absence, not failure — the same key the rest of the trace-free path uses.
    //
    // `FindClosest` measures to `TerrainMeta.Path.Monuments`, and `landmarks.json` records each
    // entry's `position`, which is the pose `AddPrefab` was called with. So with no capture the set
    // is this run's own Monument spawns. Only the positions are wanted here, which is why this does
    // not go through `connects::from_spawns` — that rebuilds `Type`, `Bounds` and the connectors
    // too, and inherits `place`'s 1e-5 connector residual for fields nothing on this path reads.
    let landmarks = ctx.input_dir.join("landmarks.json");
    ctx.profile.time("grid: landmarks", || {
        if landmarks.is_file() {
            return runfile::monument_positions(&landmarks);
        }
        let derived: Vec<Vec3> = ctx
            .spawns
            .iter()
            .filter(|spawn| spawn.category == "Monument")
            .map(|spawn| spawn.position)
            .collect();
        // Refused rather than run empty: `paths` panics outright on a node whose monument is
        // missing ("a path node without a monument — landmarks.json listed none"), so an empty set
        // is a crash later rather than a thinner answer here.
        if derived.is_empty() {
            return Err("no landmarks.json and this run has placed no Monument, so FindClosest has \
                        nothing to measure to"
                .to_string());
        }
        Ok(derived)
    })
}

/// Opens the bake for whatever the *spawned* prefabs ask for.
///
/// Keyed on the spawn list rather than the folder: only `tunnel-upwards` carries a placement, and at
/// size 1000 none of them spawn — so a machine with no bake at all still runs this stage there, the
/// same bargain `monument_terrain::load_textures` strikes for its modifier-only instances.
pub(super) fn load_textures(
    bakes: &crate::runtime::inputs::Bakes,
    prefabs: &[grid_dump::Prefab],
    spawns: &[spawn::Spawn],
) -> Result<crate::prefab::terrainplacement::bake::Textures, String> {
    let wanted: Vec<(&str, &str)> = spawns
        .iter()
        .flat_map(|s| &prefabs[s.prefab].placements)
        .flat_map(crate::prefab::terrainplacement::TerrainPlacement::required_guids)
        .collect();
    if wanted.is_empty() {
        return Ok(crate::prefab::terrainplacement::bake::Textures::default());
    }
    let artefact = crate::prefab::terrainplacement::bake::artefact(bakes)?;
    if !artefact.exists() {
        return Err(format!(
            "GenerateDungeonGrid needs {} baked textures this port has no bake for; no bake at {} \
             — build one with tools/placementbake, see docs/guides/PLACEMENT-BAKE.md",
            wanted.len(),
            artefact.display()
        ));
    }
    crate::prefab::terrainplacement::bake::Textures::load(&artefact, &wanted)
}

/// Prove the resolved `dungeon.json` describes *this* world before a single station is placed.
///
/// The entrance list is the stage's whole input — get it from another seed and every later phase is
/// confidently wrong — so the boundary's own `landmarks.json` arbitrates it. See
/// [`crate::prefab::dungeon::run`] for why that is available even where `dungeon.json` is not.
pub(super) fn check_entrances(
    ctx: &StageCtx,
    run_path: &std::path::Path,
    entrances: &[runfile::Entrance],
) -> Result<Vec<String>, String> {
    let borrowed: Vec<crate::prefab::dungeon::run::Placement> = entrances
        .iter()
        .map(|e| crate::prefab::dungeon::run::Placement {
            name: e.name.clone(),
            position: e.position,
            rotation: e.rotation,
        })
        .collect();
    let mut notes: Vec<String> = run_path
        .parent()
        .and_then(|from| crate::formats::runstate::borrowed_note(ctx.trace, from, "dungeon.json"))
        .into_iter()
        .collect();
    notes.extend(crate::prefab::dungeon::run::check_grid(&borrowed, ctx.input_dir)?.into_result("grid entrances")?);
    Ok(notes)
}

/// The `EnvironmentVolume` sets the stage's two query points saw.
///
/// The descent's is taken at the **sequence number of the stage's first logged check**, not with
/// `scene_before_order`: `env_volumes.json` has no `"in"`-phase delta at this order, so
/// `scene_before_order` would stop one record early and hand back a scene short by every volume the
/// preceding orders spawned. Requiring the check log rather than falling back is deliberate — a
/// short scene turns rejections into acceptances and the descent would stop at the wrong altitude.
pub(super) fn scene_at_stage(ctx: &StageCtx) -> Result<Scenes, String> {
    // Both env-volume files have to come from one run together, so this resolves the directory
    // rather than each file — see `runstate::same_world`.
    let from = match crate::formats::runstate::same_world(ctx.trace, "env_volumes.json") {
        Ok(from) => from,
        // Absence, not failure: with no capture the scene is rebuilt from what this run has placed,
        // the same derivation the monument gates use.
        //
        // **`replacement` stays `None`, not a copy of `descent`.** Phase 7's scene must include what
        // phase 6 of *this* stage spawns, which a stage-entry set cannot; a short scene turns
        // rejections into acceptances. `run` derives it from the link-chain segments instead.
        Err(_) => {
            return Ok(Scenes {
                descent: crate::stagekit::placer::scene_from_ctx(ctx)?,
                replacement: None,
                why_no_replacement: "no capture resolved for this world, so no env-volume dump was \
                                     consulted at all — runstate keys on (seed, salt, size, build) \
                                     and searches siblings of the trace, and a `generate` run's \
                                     trace is a synthesised work dir with none. Nothing is wrong \
                                     with the corpus: six traces cover 4500/1337 and all six log \
                                     order-49 checks. Closing this means deriving phase 7's scene \
                                     from the link-chain segments this stage has just spawned, not \
                                     re-capturing"
                    .to_string(),
            })
        }
    };
    if let Some(note) = crate::formats::runstate::borrowed_note(ctx.trace, &from, "env volumes") {
        crate::say!("  {note}");
    }
    let dump = envvolume::Dump::read(&from)?;
    let order = i64::from(ctx.order);
    let seq = dump
        .checks
        .iter()
        .filter(|c| c.order == order)
        .map(|c| c.seq)
        .min()
        .ok_or_else(|| {
            format!(
                "env_volume_checks.json logs no EnvironmentManager.Check at order {order}, so the \
                 scene the stage queried cannot be dated. Re-capture with the environment-volume \
                 dump enabled."
            )
        })?;
    let grown = dump.grows_during(order);
    if grown > 0 {
        crate::say!("  {grown} environment volume(s) appear during order {order}");
    }
    Ok(Scenes {
        descent: dump.scene_at(seq),
        replacement: dump.scene_at_last_check(order),
        why_no_replacement: format!(
            "the capture resolved but its env_volume_checks.json logs no check at order {order}, \
             so the scene phase 7 queried cannot be dated — re-capture this world with the \
             environment-volume dump enabled"
        ),
    })
}

/// The two moments this stage queries the volume set at. They differ by everything phase 6 spawned,
/// which is why one scene per stage is not enough here.
pub(super) struct Scenes {
    pub(super) descent: envvolume::Scene,
    /// `None` where phase 7's scene could not be dated — see [`Scenes::why_no_replacement`] for
    /// which of the two reasons, because they want opposite fixes.
    pub(super) replacement: Option<envvolume::Scene>,
    /// Why `replacement` is `None`, phrased for the reader who has to act on it.
    pub(super) why_no_replacement: String,
}

pub(super) fn blocked(reason: String) -> String {
    format!(
        "GenerateDungeonGrid is blocked: {reason}. The stage writes no map of its own — its only \
         output is spawned prefabs — so it cannot be scored from a snapshot pair alone. Re-capture \
         with MAPX_DUNGEON_DUMP=1 (probe/DungeonDump.cs) to get dungeonrules.json and dungeon.json."
    )
}
