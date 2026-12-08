//! `GenerateDungeonGrid` @49 — the train tunnels.
//!
//! Scored at size 1000 only — no 4500 spawn-list capture exists. What that proves is in [`score`].
//!
//! ## What it mutates
//!
//! Nothing by name. The whole output is `World.AddPrefab("Dungeon", ..)`, and the only map delta is
//! what those prefabs' `TerrainModifier`s leave behind: height alone at size 1000; at 4500 also
//! topology, splat and alpha.
//!
//! The spawn list is therefore the oracle, not the map: a height diff constrains where the cells
//! landed, not how many there are, which prefab each is, or anything at all about the link
//! segments, whose prefabs carry no modifiers.
//!
//! ## The eight phases
//!
//! 1. **Load and sort.** Five `Prefab.Load(useProbabilities: true, useWorldConfig: false)` calls,
//!    then `OrderByDescending(x => x.Component.Priority)` on the link array — stable, so [`descending`].
//! 2. **Entrances become stations** — [`cells::place_stations`].
//! 3. **Pathfinding** — [`paths::connect_all`], over a `PathFinder` built with `diagonals: false`,
//!    which switches the neighbour set *and* the heuristic together.
//! 4. **Connection hash** ([`paths::hash_segments`]) then the **cell fill** ([`cells::fill_cells`]).
//! 5. **The descent** — [`cells::descend`], one y offset for the whole lattice.
//! 6. **Link chains** — [`links::grow`].
//! 7. **Rail replacement** — [`replace::replace_for_rails`], only when `TerrainMeta.Path.Rails` is
//!    non-empty, which at size 1000 it is not. Scoreable only at a size with rails; it refuses on a
//!    dump predating `monumentInfo` rather than assuming that offset.
//! 8. **Spawn** — [`spawn::collect`].
//!
//! ## Transcription hazards
//!
//! These are the four places where the obvious spelling is a different algorithm.
//!
//! 0. **`num10 = num12` is assigned TWICE, the first time *above* the gates.** In both halves of the
//!    link search the best-priority watermark advances on the line above the
//!    `LinkTransition` / `LinkRadius` tests and again on acceptance, so a candidate those gates then
//!    reject has still raised it and every later prefab with a lower priority is skipped. Hoisting
//!    the assignment to the accept path silently admits candidates the game rejects. See
//!    [`links::step`].
//! 1. **`list8.Sort(Comparison)` is .NET's unstable introsort applied right after a `Shuffle`** — the
//!    shuffle is what breaks distance ties, and it can only do that because the sort does not
//!    preserve input order. Phase 7 only; unreachable at 1000. (`ListEx.Shuffle` and
//!    `ArrayEx.Shuffle` were checked and are the same body, so [`crate::prefab::order::shuffle`]
//!    serves both.)
//! 2. **`SeedRandom.Value(ref seed)` is drawn unconditionally at the top of every candidate
//!    iteration, before any `continue`** — exactly 22 draws per inner pass whatever the gates do.
//! 3. **The `switch` in the link search is on `DownType` in *both* halves**, even though the upwards
//!    half reads the `Up` member of everything else. See [`links::Direction`].
//!
//! One hazard that does **not** apply: `DungeonGridInfo.SnapPosition` is never called from here.
//!
//! Multiplicity is clean, unlike the sibling: grid records carry `count == 1` with contiguous
//! `loadIndex`, so distinct records are array slots. [`grid_dump::folder`] still expands by
//! `count`, because `Shuffle` draws `2 * length` and a silent change would desynchronise everything.

use crate::formats::runstate;
use crate::prefab::terrainmodifier;
use crate::terrain::context::Context;
use crate::unity::Vec3;

use crate::stagekit::dungeon::{grid_dump, runfile};
use crate::stagekit::{StageCtx, StageOut};

pub(crate) mod blockers;
pub(crate) mod cells;
pub(crate) mod geometry;
mod inputs;
pub(crate) mod lattice;
pub(crate) mod links;
pub(crate) mod model;
pub(crate) mod paths;
mod place;
pub(crate) mod predicates;
pub(crate) mod replace;
pub(crate) mod score;
pub(crate) mod spawn;

#[cfg(test)]
mod tests;

/// `private const int MaxDepth = 100000` — the depth every `FindPathUndirected` is given.
pub(crate) const MAX_DEPTH: i32 = 100_000;

/// `EnvironmentType` masks `IsValidPrefabPlacement` is called with: `Underground | Building` from
/// the descent, `Underground` alone from the rail-replacement filter. Both appear in
/// `env_volume_checks.json` as `typeValue` 3 and 1.
pub(crate) const TYPE_DESCENT: i32 = predicates::UNDERGROUND | predicates::BUILDING;

const ONE: Vec3 = Vec3 { x: 1.0, y: 1.0, z: 1.0 };

pub(crate) use model::{descending, Hash, Link, LinkSegment, Node, PLACEHOLDER_LINK};

use inputs::{load_textures, scene_at_stage};

pub(crate) fn run(ctx: &StageCtx) -> Result<StageOut, String> {
    let settings = inputs::settings(ctx);
    if settings.connection_type == "Tunnel" && !ctx.inputs.config.below_ground_rails {
        return Ok(crate::stagekit::unchanged(ctx));
    }
    let (prefabs, record) = inputs::load_rules_and_run(ctx)?;
    // Every phase iterates what the entrances seeded, so the game spawns nothing and draws nothing.
    if record.entrances.is_empty() {
        crate::say!("  no tunnel entrance in this world — nothing to spawn");
        return Ok(crate::stagekit::unchanged(ctx));
    }
    let mut folders = inputs::load_folders_and_sort_links(&prefabs, &record)?;

    // `TerrainMeta.Path.Rails` as phase 7 will see it: the boundary's own paths, which at this
    // order is the ring alone.
    let rails = ctx.paths_of("Rail")?;

    let scenes = ctx.profile.time("grid: env volumes", || scene_at_stage(ctx))?;
    let monuments = inputs::monument_positions(ctx)?;

    let context = crate::stagekit::boundary(ctx);

    // Its own function so the sampler's borrow of `context` ends before `apply_all` needs it
    // mutably. The split is faithful: every `World.AddPrefab` runs after all placement, so no
    // candidate is ever tested against a height map a sibling modified.
    let spawns = place::place_and_report_spawns(
        ctx,
        &context,
        &place::Inputs {
            settings: &settings,
            prefabs: &prefabs,
            record: &record,
            rails: &rails,
            scenes: &scenes,
            monuments: &monuments,
        },
        &mut folders,
    )?;

    score_against_capture(ctx, &prefabs, &spawns)?;
    apply_spawns_and_claim(ctx, context, &prefabs, &spawns)
}

/// Errors unless the spawn list is exact; prints "unscored" where no capture of this world exists.
fn score_against_capture(
    ctx: &StageCtx,
    prefabs: &[grid_dump::Prefab],
    spawns: &[spawn::Spawn],
) -> Result<(), String> {
    // The oracle must come from a capture that records the sign of a zero, or spawns read as misses
    // whose only fault is a dropped minus — see `runstate::records_negative_zero` and `score`. Any
    // capture of the same world serves.
    let oracle = ctx
        .profile
        .time("grid: locate oracle", || {
            runstate::same_world_where(ctx.trace, "prefabs.json", |path| {
                runstate::records_negative_zero(path)
            })
        })
        .unwrap_or_else(|_| ctx.trace.to_path_buf());
    if let Some(note) = runstate::borrowed_note(ctx.trace, &oracle, "prefabs.json") {
        crate::say!("  {note}");
    }
    // On a trace-free run the resolver falls back to the work directory, which has no
    // `prefabs.json`; scoring is then skipped, loudly — the spawns are produced either way.
    if oracle.join("prefabs.json").is_file() {
        let summary = score::report(&oracle, prefabs, spawns)?;
        crate::say!("  {}", summary.headline());
        if !summary.is_exact() {
            for failure in summary.failures.iter().take(10) {
                crate::say!("    {failure}");
            }
            return Err(summary.headline());
        }
    } else {
        crate::say!("  {} tunnel prefabs spawned, unscored — no prefabs.json for this world", spawns.len());
    }
    Ok(())
}

fn apply_spawns_and_claim(
    ctx: &StageCtx,
    mut context: Context,
    prefabs: &[grid_dump::Prefab],
    spawns: &[spawn::Spawn],
) -> Result<StageOut, String> {
    // `World.SpawnPrefab` applies placements and then modifiers. Dropping placements is invisible at
    // size 1000 — no `tunnel-upwards` prefab spawns there.
    let mut maps = crate::prefab::terrainplacement::maps::Maps::new(
        &context.terrain,
        std::mem::take(&mut context.height),
        std::mem::take(&mut context.topology),
        context.biome.to_vec(),
        std::mem::take(&mut context.splat),
        // A boundary captured without MAPX_SNAPSHOT_FULL carries neither. The placements here set
        // `AlphaMap`, so an absent alpha map is a capture that cannot answer this stage rather than
        // a layer to invent — `claim` drops an empty one instead of claiming it zero-length.
        // Off the input: `boundary` carries no alpha.
        ctx.input.alpha.clone().unwrap_or_default(),
        ctx.switches,
        ctx.debug,
    )?;
    let textures = load_textures(&ctx.inputs.bakes, prefabs, spawns)?;

    for spawn in spawns {
        // The round trip is the caller's, not `apply_all`'s — these are pre-`AddPrefab` rotations
        // this stage computed itself. See `quat::add_prefab_euler_round_trip`.
        let rot = crate::unity::quat::add_prefab_euler_round_trip(spawn.rotation);
        let prefab = &prefabs[spawn.prefab];
        for placement in &prefab.placements {
            crate::prefab::terrainplacement::apply::apply(
                placement,
                &textures,
                &mut maps,
                spawn.position,
                rot,
                spawn.scale,
            )
            .map_err(|e| format!("{}: {e}", prefab.name))?;
        }
        terrainmodifier::apply_all(
            &mut terrainmodifier::Maps {
                terrain: &context.terrain,
                height: &mut maps.height,
                topology: &mut maps.topology,
                splat: &mut maps.splat,
                biome: &maps.biome,
                alpha: Some(&mut maps.alpha),
                // No dungeon prefab carries a `TerrainPlacementBlocked`; the decor placers are the
                // only spawners that do.
                placement: None,
            },
            &prefab.modifiers,
            spawn.position,
            rot,
            spawn.scale,
        );
    }
    // `World.AddPrefab("Dungeon", ..)` — the raw rotation, which `Added::new` converts. The list
    // just scored bit-for-bit against `prefabs.json` above, so this cannot be stale.
    let added = spawns
        .iter()
        .map(|s| {
            crate::formats::addprefab::Added::new(
                "Dungeon",
                prefabs[s.prefab].id,
                s.position,
                s.rotation,
                s.scale,
            )
        })
        .collect();
    // Not `crate::stagekit::claim`, which reads the four maps back off `Context` — they were moved into
    // `maps` above. Alpha is claimed only when the boundary captured one: an empty claim would be
    // diffed as a zero-length map against the game's real one.
    let some = |v: Vec<u8>| (!v.is_empty()).then_some(v);
    Ok(StageOut {
        added,
        height: Some(maps.height),
        topology: Some(maps.topology),
        splat: some(maps.splat),
        alpha: some(maps.alpha),
        placement: context.placement,
        ..StageOut::default()
    })
}
