//! The stage's own `World.AddPrefab` calls — the placement half, run rather than taken from the
//! capture.
//!
//! **A different claim from the layer deltas beside it, and deliberately kept apart.** The terrain
//! half applies the monuments `landmarks.json` recorded, which is the capture's answer; this
//! re-derives which monuments the stage would have chosen. Scoring them together would let a correct
//! terrain application hide a wrong selection, or the reverse — so `StageOut::added` answers to
//! `prefabs.json` and the layers answer to the snapshot, independently.
//!
//! Everything between the scene fields and the attempt loop lives in [`crate::stagekit::monument::stage`], which
//! `worldgen-lab replay` shares; what is here is the wiring from a `StageCtx` to that, plus the decision
//! about what a missing input means.

use crate::stagekit::StageCtx;

mod inputs;

pub(super) use inputs::{derived_placed, resolved_scene};

/// Non-fatal on a missing input, and loud about it.
///
/// An instance that claims nothing leaves the `.map`'s `Monument` records borrowed from the
/// reference, and the chain's emit names the borrow on its own line — so this cannot pass silently.
/// Erroring instead would fail scored terrain rows on a trace captured with `MAPX_MONUMENT_RULES=0`.
pub(crate) fn select(ctx: &StageCtx) -> Vec<crate::formats::addprefab::Added> {
    // The search is the most expensive thing any stage does; skip it when nobody will read the
    // result. See `StageCtx::claims`.
    if !ctx.claims {
        return Vec::new();
    }
    // `PlaceMonumentsRoadside` shares this stage's *terrain* half — that is why the registry points
    // it here — but it declares its own `Process` and picks its monuments off the road spline. The
    // terrain half is the same code for both; the selection is not, and running this one for it
    // would place monuments by the wrong algorithm and claim them as if they were right.
    if ctx.class != "PlaceMonuments" {
        return Vec::new();
    }
    match run(ctx) {
        Ok(added) => added,
        Err(message) => {
            crate::say!("  no AddPrefab claim: {message}");
            Vec::new()
        }
    }
}

/// The selection, with its failure propagated rather than noted.
///
/// [`select`] is deliberately lenient, but leniency erases the distinction the trace-free path
/// needs: **"the search ran and found nothing" and "the search could not run" are different answers
/// and only the second is a defect.** Most instances legitimately place nothing at size 1000, so an
/// empty return is never treated as failure.
pub(crate) fn strict(ctx: &StageCtx) -> Result<Vec<crate::formats::addprefab::Added>, String> {
    if !ctx.claims || ctx.class != "PlaceMonuments" {
        return Ok(Vec::new());
    }
    run(ctx)
}

/// Whether a failed selection is survivable, which depends entirely on there being a capture.
///
/// Against a trace the terrain half still has `landmarks.json` to apply, so failure is survivable.
///
/// **With no capture it is not.** The terrain half then derives its placements from this
/// selection, so an empty return is a monument stage that silently places nothing yet reports `ok`
/// — and downstream layout stages route around nothing and also say `ok`. Keyed on `snapshots/`
/// like every other trace-free rule.
pub(crate) fn must_succeed(ctx: &StageCtx) -> bool {
    !ctx.trace.join("snapshots").is_dir()
}

fn run(ctx: &StageCtx) -> Result<Vec<crate::formats::addprefab::Added>, String> {
    if crate::stagekit::monument::stage::returns_early(ctx.fields, ctx.terrain.size) {
        crate::say!("  AddPrefab: this instance returns before loading a prefab (MinWorldSize / NexusOnly)");
        return Ok(Vec::new());
    }
    // Prefab metadata, not map data — the same rule that lets `pathConnects` be borrowed, and
    // `monument::rules` is the reader built for it: it finds a `monuments.json` that actually carries
    // rule arrays, and pulls one folder out of a gigabyte by byte scan rather than parsing it.
    //
    // Existence is the wrong test: world captures run with `MAPX_MONUMENT_RULES=0` and carry a
    // `monuments.json` whose attribute arrays are all `null`; selecting from it silently misplaces
    // every monument (no decor components, no anchors).
    // Timed apart from the search on purpose — see `crate::stagekit::monument::rules`.
    let config = &ctx.inputs.config;
    let by_folder: Vec<Vec<crate::prefab::monument::MonumentPrefab>> = crate::stagekit::monument::stage::folders(ctx.fields)
        .iter()
        .map(|folder| {
            // `Process` skips the folder outright, before `Prefab.Load`.
            if folder.contains("underwater_lab") && !config.underwater_labs {
                return Ok(Vec::new());
            }
            let records = ctx.profile.time("rules read", || {
                crate::stagekit::monument::rules::read_allowed(ctx.trace, ctx.inputs, folder)
            })?;
            // Timed apart from the read because they fail in opposite directions: the read is
            // bounded by the file and the convert by how much of each record it walks, and the
            // dump makes a record ~1.9 MB of which the port wants a few hundred bytes.
            ctx.profile.time("rules convert", || {
                records.iter().map(crate::prefab::monument::one).collect::<Result<Vec<_>, _>>()
            })
        })
        .collect::<Result<_, String>>()?;
    let mut loaded = ctx.profile.time("monument: load", || {
        crate::stagekit::monument::stage::load(ctx.fields, ctx.seed, ctx.terrain.size, by_folder)
    })?;
    let mask = super::height_blend::mask_of(ctx)?;
    ctx.profile.time("monument: blend cells", || super::height_blend::attach(ctx, &mut loaded, mask))?;
    if loaded.arranged.is_empty() {
        crate::say!("  AddPrefab: every folder of this instance is skipped or filtered out");
        return Ok(Vec::new());
    }

    // `TerrainMeta.Path.Monuments` as this stage found it — every monument every earlier instance
    // placed. Cross-stage state, so it comes from the boundary rather than being rebuilt.
    let landmarks = ctx.input_dir.join("landmarks.json");
    let placed = if landmarks.exists() {
        crate::stagekit::monument::landmarks::read(&landmarks)?
    } else {
        ctx.profile.time("monument: placed derive", || derived_placed(ctx))?
    };

    // The capture's scene set wins wherever one exists — it is what every scored monument row was
    // scored against. With no capture the set is REBUILT from the prefabs this run has already
    // placed, which is what the game does anyway: `World.AddPrefab` instantiates each one with its
    // colliders, so the scene at this order is exactly those prefabs' own volumes. See
    // `crate::prefab::envvolume::bake`.
    let scene = ctx.profile.time("monument: scene derive", || resolved_scene(ctx))?;
    // `MAPX_PLACED_DUMP=<order>`: this order's distance and volume inputs, one line each, so a replay
    // and a trace-free run can be diffed input by input.
    if ctx.debug.placed_dump.as_deref() == Some(ctx.order.to_string().as_str()) {
        for (i, m) in placed.monuments.iter().enumerate() {
            let name = placed.names.get(i).map(String::as_str).unwrap_or("?");
            let (p, e) = (m.position, m.extents);
            crate::say!("  PLACED_M {name} {:.3} {:.3} {:.3} ext {:.3} {:.3} {:.3}", p.x, p.y, p.z, e.x, e.y, e.z);
        }
        for e in &placed.dungeon_entrances {
            crate::say!("  PLACED_E {:.3} {:.3} {:.3}", e.x, e.y, e.z);
        }
        crate::say!("  PLACED_SCENE {}", scene.as_ref().map_or(0, |s| s.volumes.len()));
    }
    let boat = ctx.profile.time("monument: boat path", || crate::stagekit::monument::boatpath::BoatPath::new(ctx.input.water.as_deref()));
    let world = crate::stagekit::monument::placement::World { env_volumes: scene.as_ref(), boat: Some(&boat) };

    let sampler = ctx.input.sampler(crate::unity::slerp::Model::default(), true);
    let exec = crate::stagekit::monument::placement::Exec { par: ctx.par, timed: ctx.profile.enabled() };
    let outcome = ctx.profile.time("monument search", || {
        crate::stagekit::monument::stage::place(&loaded, ctx.terrain, &sampler, ctx.world_seed, &placed, world, exec)
    });
    outcome.clock.report(ctx.profile, &outcome.funnel);

    // `evaluated` and not only `rejected`: a gate that rejects nothing and a gate that never runs
    // produce identical output, and only one of those is a pass. See `crate::stagekit::monument::boatpath`.
    if boat.evaluated() > 0 {
        crate::say!("  boat gate: {} evaluated, {} rejected", boat.evaluated(), boat.rejected());
    }
    let f = &outcome.funnel;
    if ctx.profile.enabled() {
        crate::say!("  rolls   attempts {} / filtered {}", f.attempts, f.filtered);
    }
    crate::say!(
        "  funnel  candidates {} / measured {} / scored {} / beat best {} / filters {} / anchors {} / \
         placement {} / accepted {}",
        f.candidates, f.measured, f.scored, f.beat_best, f.past_filters, f.past_anchors, f.past_placement, f.accepted,
    );
    // The counters that mean "untested", printed rather than swallowed: a stage that reached a gate
    // it could not evaluate has over-accepted, and its claim may be right for the wrong reason.
    for (count, what) in [
        (outcome.gates_skipped, "an unported rule gate"),
        (outcome.environment_volumes_skipped, "CheckEnvironmentVolumes with no scene"),
        (outcome.boat_checks_skipped, "the Boat gate with no water map"),
    ] {
        if count > 0 {
            crate::say!("  {count} candidates reached {what} — untested, the port over-accepts");
        }
    }
    // Printed per stage, not only aggregated by the chain's per-category diff: an instance placing
    // the right *number* of the wrong monuments matches on count, and this is the cheapest place to
    // see which ones.
    let added = crate::stagekit::monument::stage::added(&loaded, &outcome);
    for record in &added {
        crate::say!(
            "  AddPrefab Monument {} at ({:.3}, {:.3}, {:.3})",
            record.id, record.position.x, record.position.y, record.position.z
        );
    }
    if added.is_empty() {
        crate::say!("  AddPrefab: this instance places nothing");
    }
    Ok(added)
}
