//! The placed-monument list and the env-volume scene the selection's gates read.

use crate::stagekit::StageCtx;

/// `TerrainMeta.Path.Monuments` as the distance gates see it, rebuilt from this run's own spawns.
///
/// The gates want each placed monument's world OBB, which `landmarks.json` records as `obbBounds`.
/// Composed here from the spawn transform and `monumentInfo.Bounds` — the same two sources
/// [`crate::stagekit::monument::connects::from_spawns`] uses for the terrain half.
///
/// **`dungeon_entrances` is rebuilt too, even before `GenerateDungeonGrid` runs:** a
/// `DungeonGridInfo` registers when its prefab is instantiated (e.g. as a child of `harbor_2`), not
/// when the grid stage runs. Leaving it empty lets `min_dungeon_entrance` accept sites the game rejects.
///
/// The positions come from the same anchors `stagekit::dungeon::bake` reads, composed onto this run's spawns. A
/// prefab with no anchor contributes none, which is how every monument that carries no entrance falls
/// out without being special-cased.
pub(in super::super) fn derived_placed(ctx: &StageCtx) -> Result<crate::stagekit::monument::distanceinfo::Placed, String> {
    let rules = ctx.asset_rules()?;
    // Not only the "Monument" category: a root `MonumentInfo` registers whoever spawned it — e.g. the
    // power substations `PlacePowerlineObjects` places, which the lighthouse's
    // `DistanceDifferentType = Any` gate measures against.
    // Decor is skipped only because it is 90% of spawns and never carries one.
    let names_of = |keep: &dyn Fn(&str) -> bool| {
        let mut names: Vec<String> = ctx
            .spawns
            .iter()
            .filter(|s| keep(&s.category))
            .filter_map(|s| rules.by_id(s.id).map(|p| p.name.clone()))
            .collect();
        names.sort();
        names.dedup();
        names
    };
    let names = names_of(&|c| c == "Monument");
    if names.is_empty() {
        return Ok(crate::stagekit::monument::distanceinfo::Placed::default());
    }
    // The Monument category resolves as it always has; the rest only fills gaps, so it can never
    // move the file those records come from.
    let mut info = ctx.profile.time("placed: monument records", || crate::stagekit::monument::rules::read(ctx.trace, ctx.inputs.rules_pin(), &names))?;
    let others = ctx.profile.time("placed: other records", || {
        crate::stagekit::monument::rules::read_present(ctx.trace, ctx.inputs.rules_pin(), &names_of(&|c| c != "Monument" && c != "Decor"))
    })?;
    for (name, record) in others {
        info.entry(name).or_insert(record);
    }
    // Absent when the libraries are not supplied. The entrance list is then empty, which
    // under-rejects — so it is a warning rather than a silent fallback.
    let anchors = match ctx.profile.time("placed: dungeon library", || crate::stagekit::dungeon::bake::open(&ctx.inputs.bakes)) {
        Ok(library) => Some(library),
        Err(reason) => {
            crate::say!("  dungeon entrances not modelled in the distance gate: {reason}");
            None
        }
    };

    let mut placed = crate::stagekit::monument::distanceinfo::Placed::default();
    for spawn in ctx.spawns {
        let Some(prefab) = rules.by_id(spawn.id) else { continue };
        // Children after their root, from ANY category — `Path.Monuments` order, and the reason a
        // root-only list under-rejects: the Dungeon intersections' `train_tunnel_double_entrance`s
        // are monuments too. See `stagekit::monument::connects::from_spawns`.
        let children = |placed: &mut crate::stagekit::monument::distanceinfo::Placed| {
            let Some(library) = anchors.as_ref() else { return };
            for child in library.monuments(&prefab.name) {
                let root = crate::unity::matrix::Matrix4x4::trs(
                    spawn.position,
                    crate::stagekit::monument::connects::stored_rotation(spawn),
                    spawn.scale,
                );
                let (position, rotation, lossy) = crate::unity::matrix::decompose(
                    &crate::unity::matrix::multiply(&root, &child.local),
                );
                placed.names.push(child.name.clone());
                placed.monuments.push(crate::unity::gjk::Obb::new(
                    position,
                    lossy,
                    rotation,
                    crate::unity::gjk::Bounds::from_size(child.center, child.size),
                ));
            }
        };
        // A record at all means a root `MonumentInfo` — the dump holds no other kind. The substations'
        // records carry no `monumentInfo` block; their bounds are zero, which `bounds` defaults to.
        let Some(record) = info.get(&prefab.name).filter(|_| spawn.category != "Decor") else {
            children(&mut placed);
            continue;
        };
        let bounds = |key: &str| {
            record
                .path(&format!("monumentInfo.Bounds.{key}"))
                .and_then(crate::formats::json::Value::vec3)
                .map(|c| crate::unity::v3(c[0], c[1], c[2]))
                .unwrap_or_default()
        };
        let size = bounds("size");
        // **A zero-size monument is kept, as a degenerate box.** Don't borrow `landmarks::boxes`'
        // skip: that feeds `PlaceWaterTreatmentPipes.CheckMonuments`; the distance gates mirror
        // `landmarks::read`, which pushes **every** entry, and skipping blinds them to e.g. the lighthouse.
        if let Some(entrances) = anchors.as_ref() {
            let placement = crate::unity::matrix::Matrix4x4::trs(
                spawn.position,
                crate::unity::quat::Quat::euler(spawn.euler.x, spawn.euler.y, spawn.euler.z),
                spawn.scale,
            );
            for anchor in entrances.anchors(&prefab.name) {
                let world = crate::unity::matrix::multiply(&placement, &anchor.local);
                placed.dungeon_entrances.push(crate::unity::matrix::decompose(&world).0);
            }
        }
        placed.names.push(prefab.name.clone());
        placed.monuments.push(crate::unity::gjk::Obb::new(
            spawn.position,
            crate::unity::v3(1.0, 1.0, 1.0),
            crate::unity::quat::Quat::euler(spawn.euler.x, spawn.euler.y, spawn.euler.z),
            crate::unity::gjk::Bounds::from_size(bounds("center"), size),
        ));
        children(&mut placed);
    }
    Ok(placed)
}

/// The scene's environment volumes, rebuilt from what this run has placed.
///
/// Needs the per-prefab library, which `tools/prefabbake` produces from the shipped bundles and
/// `MAPX_ENV_VOLUMES` points at. Without it the gate cannot be evaluated at all, and a monument
/// stage that skips the gate places where the game would not — so this refuses rather than running
/// an unguarded search.
fn derived_scene(ctx: &StageCtx) -> Result<crate::prefab::envvolume::Scene, String> {
    crate::stagekit::placer::scene_from_ctx(ctx)
}

/// The capture's scene set where one exists, else the set rebuilt from this run's own spawns.
///
/// Shared with [`super::super::roadside`], which needs the identical resolution: both stages run
/// `ApplyEnvironmentVolumeChecks` and `CheckEnvironmentVolumes` against whatever the scene held at
/// their order, and two spellings of "which scene" could drift apart silently.
pub(in super::super) fn resolved_scene(ctx: &StageCtx) -> Result<Option<crate::prefab::envvolume::Scene>, String> {
    match crate::formats::runstate::same_world(ctx.trace, "env_volumes.json") {
        Ok(path) => Ok(crate::prefab::envvolume::Dump::shared_volumes(&path)?
            .as_ref()
            .map(|dump| dump.scene_before_order(i64::from(ctx.order)))),
        Err(absent) => {
            Ok(Some(derived_scene(ctx).map_err(|e| format!("{e}\n    (no capture: {absent})"))?))
        }
    }
}
