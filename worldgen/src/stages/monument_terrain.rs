//! `PlaceMonuments`' terrain application — what `World.AddPrefab` does *after* a monument has been
//! placed.
//!
//! ```csharp
//! World.AddPrefab(category, prefab, position, rotation, scale)
//!   -> Serialization.AddPrefab(...)
//!   -> rotation = Quaternion.Euler(rotation.eulerAngles);      // native round trip
//!   -> World.SpawnPrefab -> prefab.ApplyTerrainPlacements(...)
//!                        -> prefab.ApplyTerrainModifiers(...)
//! ```
//!
//! So the layer delta of a monument stage is produced one monument at a time inside `AddPrefab`,
//! from the prefab's authored rule attributes — not by `Process` itself. Both halves run here, in
//! that order: [`crate::prefab::terrainplacement`] then [`crate::prefab::terrainmodifier`].
//!
//! # What this stage does and does not port
//!
//! It takes the *placement* from the capture: the monuments this order added are the tail of the
//! `-out` snapshot's `landmarks.json` past the `-in` one's. The placement half is a separate port
//! (`placement.rs`, docs/spec/PLACEMENT-SPEC.md) and is not re-run here, so a green row means the terrain
//! application is exact **given** the right monuments, not that the stage as a whole is reproduced.
//!
//! Every instance runs now that the texture bake covers the corpus; [`bake`](crate::prefab::terrainplacement::bake) resolves the
//! `Texture2DRef` guids, and a placement whose textures it cannot supply
//! ([`TerrainPlacement::writes`]) is an error naming the prefab rather than a partial map. Which
//! instances are *registered* is a separate question — see the comment in `stages/registry.rs`.
//!
//! # Spawn transforms, not `landmarks.json` transforms
//!
//! [`added_by_this_stage`] takes each monument from `landmarks.json`, which the probe writes from
//! the spawned `Transform`:
//!
//! ```csharp
//! { "rotation", ... transform.rotation ... },
//! { "scale",    Xyz(transform.lossyScale) },
//! ```
//!
//! Both are matrix readbacks (`lossyScale` renders an exact `1.0` as `1.00000024`), one to two ulps
//! from the `rotation`/`scale` `World.SpawnPrefab` actually passes, and that ulp is amplified by the
//! stamp texture gradients into hundreds of wrong cells. [`use_spawn_transforms`] takes them from
//! `placement-matrices.json` instead; see [`crate::formats::placementmatrix`].
//!
//! Instances that place nothing (e.g. "Mountains" below size 5000) score green over unchanged bytes;
//! see docs/status/COVERAGE.md.

use crate::formats::json::Value;
use crate::unity::quat::Quat;
use crate::stagekit::{StageCtx, StageOut};
use crate::prefab::terrainplacement::maps::Maps;
use crate::prefab::terrainplacement::{self, apply::apply_with as apply_placement, TerrainPlacement};
use crate::unity::Vec3;
use crate::stagekit::monument::rules;
use crate::prefab::terrainmodifier;

mod height_blend;
mod output;
mod placements;
mod roadside;
mod select;

use output::{claim, load_textures, roads};
use placements::{added_by_this_stage, from_selection, use_spawn_transforms};
use select::select;

/// One monument as `landmarks.json` recorded it after `AddPrefab` spawned it — which is the
/// transform `ApplyTerrainPlacements` and `ApplyTerrainModifiers` were called with, including the
/// `Quaternion.Euler` round trip `AddPrefab` applies before spawning.
struct Placement {
    name: String,
    position: Vec3,
    rotation: Quat,
    scale: Vec3,
}

pub(crate) fn run(ctx: &StageCtx) -> Result<StageOut, String> {
    // Absence, not failure: a capture that HAS the file and disagrees with itself is a real error
    // and must not be swallowed by a fallback. Only "there is no landmarks.json here" routes to the
    // port's own selection — which is the trace-free path and nothing else.
    let capture = ctx.input_dir.join("landmarks.json").is_file();
    // Selection is lenient against a capture, strict without one; an empty result from a selection
    // that DID run is a real answer, so only the error is refused, never the emptiness.
    // `PlaceMonumentsRoadside` declares its own `Process` but shares this terrain half, so the
    // selection forks here and nowhere else. It runs with a capture too (that is how `added` is
    // scored against `prefabs.json`), but the terrain half then still applies `landmarks.json` —
    // a claim and an application, kept apart on purpose.
    //
    // Not gated on `ctx.claims`: this selection is not only a claim, it is what the terrain half
    // derives its placements from, so skipping it would silently apply nothing.
    let roadside = match (ctx.class == "PlaceMonumentsRoadside")
        .then(|| roadside::run(ctx))
    {
        Some(Ok(selected)) => Some(selected),
        // Same split `select` draws: a stage that could not run is a defect only where nothing else
        // can answer for it. With a `snapshots/` dir something can, so the failure is a note.
        Some(Err(message)) if !select::must_succeed(ctx) => {
            crate::say!("  no AddPrefab claim: {message}");
            None
        }
        Some(Err(message)) => return Err(message),
        None => None,
    };
    let added = match &roadside {
        Some(selected) => selected.added.clone(),
        None if capture => select(ctx),
        None if ctx.class == "PlaceMonumentsRoadside" => {
            return Err(format!("{}'s selection could not run and no capture answers for it", ctx.class))
        }
        None => ctx.profile.time("monument: select (all of it)", || select::strict(ctx))?,
    };
    let mut placed = if capture {
        added_by_this_stage(ctx)?
    } else {
        ctx.profile.time("monument: from selection", || from_selection(ctx, &added))?
    };
    use_spawn_transforms(ctx, &mut placed)?;
    let input = ctx.input;
    let mut maps = ctx.profile.time("monument: maps clone", || Maps::new(
        ctx.terrain,
        input.height.clone(),
        input.topology.clone(),
        input.biome.to_vec(),
        input.splat.clone(),
        // Absent from a boundary captured without MAPX_SNAPSHOT_FULL; the alphamap guard below
        // refuses rather than indexing an empty vector. (No water: `ApplyWater` is empty on both
        // `TerrainPlacement` subclasses.)
        input.alpha.clone().unwrap_or_default(),
        ctx.switches,
        ctx.debug,
    ))?;

    // An instance below its prefabs' `MinWorldSize` places nothing, which is a real answer rather
    // than a missing one: "Mountains" adds no monument below size 5000, so every layer is
    // unchanged. Claiming them says so; erroring would fail a stage that is behaving.
    if placed.is_empty() {
        return Ok(StageOut { added, paths: roads(&roadside), ..claim(ctx, maps) });
    }

    let mut names: Vec<String> = placed.iter().map(|p| p.name.clone()).collect();
    names.sort();
    names.dedup();
    let rules = rules::read(ctx.trace, ctx.inputs, &names)?;

    // Parsed up front so the artefact is opened once and only the maps in play are decompressed —
    // the biggest single entry is 2049x2049 and the load is the expensive part of the stage.
    let placements: Vec<Vec<TerrainPlacement>> = placed
        .iter()
        .map(|monument| {
            terrainplacement::read(array(&rules[&monument.name], "terrainPlacements"))
                .map_err(|e| format!("{}: {e}", monument.name))
        })
        .collect::<Result<_, _>>()?;
    let wanted: Vec<(&str, &str)> =
        placements.iter().flatten().flat_map(TerrainPlacement::required_guids).collect();
    let textures =
        ctx.profile.time("monument: placement textures", || load_textures(&placed, &placements, &wanted, ctx))?;

    // A boundary without alpha.bin can still reach `SetAlpha`; refuse instead of panicking on an
    // empty vector, which would take the whole sweep row with it.
    if maps.alpha.is_empty()
        && placements.iter().flatten().any(|p| p.writes().contains(&"alphamap"))
    {
        return Err(format!(
            "order {} writes alphamap and this boundary has no alpha.bin — re-capture with \
             MAPX_SNAPSHOT_FULL=1; 4500-1337-connect and 4500-1337-all2 carry it",
            ctx.order
        ));
    }

    let asset_rules = ctx.asset_rules()?;
    // Carried forward, not started empty: the rail and road rings blocked their spans long before
    // this stage, and claiming a fresh map would unblock every one of them.
    let mut placement = ctx
        .input
        .placement
        .clone()
        .unwrap_or_else(|| vec![false; ctx.terrain.splat_len()]);

    // Per monument, placements then modifiers, because that is `World.SpawnPrefab`'s order and it
    // is observable: a modifier writes topology, and the next monument's `AutoCliffTopology` pass
    // reads topology to decide whether to touch a cell.
    ctx.profile.time("monument: apply", || -> Result<(), String> {
    for (monument, placements) in placed.iter().zip(&placements) {
        let named = |e: String| format!("{}: {e}", monument.name);
        for placement in placements {
            apply_placement(
                &ctx.par,
                placement,
                &textures,
                &mut maps,
                monument.position,
                monument.rotation,
                monument.scale,
            )
            .map_err(named)?;
        }
        // `assetrules.json` in preference to `monuments.json`: the monument dump records only the
        // ROOT's components, and modifiers can live on children (`sphere_tank`'s two
        // `TerrainPlacementBlocked`). Where both hold a prefab they agree, so this is a superset.
        // Falls back when the prefab is absent from the asset rules or carries nothing there.
        let from_assets = asset_rules
            .by_name(&monument.name)
            .map(|prefab| prefab.rule("terrainModifiers"))
            .filter(|mods| !mods.is_empty());
        let modifiers = match from_assets {
            Some(mods) => terrainmodifier::read(mods),
            None => terrainmodifier::read(array(&rules[&monument.name], "terrainModifiers")),
        }
        .map_err(|e| named(e.clone()))?;
        // The full modifier view, not the topology-only entry point: `monument/large` carries
        // `TerrainHeightSet`, `TerrainSplatSet` and `TerrainCarve` as well as the topology adds,
        // and this stage claims every layer they write.
        terrainmodifier::apply_all(
            &mut terrainmodifier::Maps {
                terrain: ctx.terrain,
                height: &mut maps.height,
                topology: &mut maps.topology,
                splat: &mut maps.splat,
                biome: &maps.biome,
                alpha: Some(&mut maps.alpha),
                // Monument prefabs do carry `TerrainPlacementBlocked` (on child GameObjects).
                placement: Some(&mut placement),
            },
            &modifiers,
            monument.position,
            monument.rotation,
            monument.scale,
        );
    }
    Ok(())
    })?;

    Ok(StageOut { added, paths: roads(&roadside), placement: Some(placement), ..claim(ctx, maps) })
}

fn array<'a>(entry: &'a Value, key: &str) -> &'a [Value] {
    entry.get(key).map(Value::array).unwrap_or_default()
}

#[cfg(test)]
mod tests;
