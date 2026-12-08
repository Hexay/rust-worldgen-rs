//! What the placer stages share: the loaded prefab, the funnel counters and the placement record.
//!
//! `Prefab.Load` returns the same object to all of them, so the rule arrays, the transform and the
//! priority are described once here rather than per stage. What differs is the *walk* — one
//! orientation per site in `PlaceDecorUniform`, 112 per prefab per site in `PlaceCliffsUniform` —
//! and that lives in each stage module.
//!
//! The two submodules are the rest of what they share:
//!
//! - [`rules`] — a stage's scene fields and its decor folder.
//! - [`setup`] — the folder load, header line and claim the decor-folder stages share.
//! - [`slice`] — the cross-process cache that keeps a per-boundary process off a 254 MB parse.
//!
//! Monument-folder loading and the `landmarks.json` oracle live in [`crate::stagekit::monument::rules`]
//! and [`crate::oracle::spawndump`].

mod derived_scene;
pub(crate) mod rules;
mod setup;
pub mod slice;

pub(crate) use derived_scene::{scene_from_ctx, scene_from_ctx_and};
pub(crate) use setup::Decor;

use crate::terrain::context::Context;
use crate::prefab::decor_component::DecorComponent;
use crate::prefab::terrain_checks::{TerrainCheck, TerrainFilter};
use crate::unity::quat::Quat;
use crate::prefab::terrainmodifier::{self, Maps};
use crate::unity::Vec3;

pub(crate) use rules::{load_prefabs, resource_folder, sibling_dump, site_count, try_filter_mode};

/// [`terrainmodifier::Modifier`] under the name these stages use.
pub(crate) type TerrainModifier = terrainmodifier::Modifier;

/// `World.AddPrefab` -> `World.SpawnPrefab` for one accepted placement: the rotation round trip,
/// then the modifier walk against the stage's live maps.
///
/// **The round trip is the game's, and it is the caller's, not the modifier walk's.** Read out of
/// the dedicated server's `Assembly-CSharp.dll` (build 287):
///
/// ```csharp
/// // World.AddPrefab
/// Serialization.AddPrefab(category, prefab.ID, position, rotation, scale);   // records the RAW rotation
/// if (!Cached) {
///     rotation = Quaternion.Euler(rotation.eulerAngles);                     // <- here, once
///     SpawnPrefab(category, prefab, position, rotation, scale);
/// }
/// // World.SpawnPrefab
/// prefab.ApplyTerrainPlacements(position, rotation, scale);
/// prefab.ApplyTerrainModifiers(position, rotation, scale);
/// GameObject instance = prefab.Spawn(position, rotation, scale);             // the Transform normalise
/// ```
///
/// So the round trip covers the placements, the modifiers and the spawn record alike, and it is
/// **not** the `Transform` setter's `NormalizeSafe` — that happens one call later, inside
/// `prefab.Spawn`. `stages/pathobjects/spawn.rs` spells the same two lines at the same point for
/// the same reason; doing it here keeps [`terrainmodifier::apply_all`] answering to exactly one
/// convention.
///
/// `Placed.rot` keeps the raw rotation, because `Serialization.AddPrefab` above records that one
/// and `prefabs.json` is what a placement is scored against.
pub(crate) fn spawn_prefab(
    context: &mut Context,
    modifiers: &[TerrainModifier],
    pos: Vec3,
    rot: Quat,
    scale: Vec3,
) {
    let euler = rot.euler_angles();
    let rot = Quat::euler(euler.x, euler.y, euler.z);

    let mut maps = Maps {
        terrain: &context.terrain,
        height: &mut context.height,
        topology: &mut context.topology,
        splat: &mut context.splat,
        biome: &context.biome,
        // No decor prefab carries a TerrainCarve — `load_prefabs` would have to have read one, and
        // none of the eight folders these stages load does. A caller that grows one gets a panic
        // out of `apply_one` rather than a silently dropped write.
        alpha: None,
        placement: context.placement.as_mut(),
    };
    terrainmodifier::apply_all(&mut maps, modifiers, pos, rot, scale);
}

/// The `TerrainFootprint` each named prefab carries, in order. Refuses without
/// `MAPX_FOOTPRINTS` rather than guessing.
pub(crate) fn footprints<'a>(
    ctx: &crate::stagekit::StageCtx,
    names: impl Iterator<Item = &'a str>,
) -> Result<Vec<Option<crate::prefab::terrainfootprint::Footprint>>, String> {
    let library = crate::prefab::terrainfootprint::bake::load(ctx.inputs.bakes.footprints.as_deref())?;
    let found: Vec<Option<crate::prefab::terrainfootprint::Footprint>> =
        names.map(|name| library.find(name).cloned()).collect();
    let carried = found.iter().filter(|f| f.is_some()).count();
    crate::say!(
        "  footprints: {carried} of {} prefabs carry one (library holds {} across {} prefabs)",
        found.len(),
        library.total(),
        library.prefabs(),
    );
    Ok(found)
}

/// The `EnvironmentVolume` set as it stood *before* this order, for `ApplyEnvironmentVolumeChecks`.
///
/// `None` when no capture of this world carries an `env_volumes.json`, which is only legal if no
/// prefab in the folder has a check — the stages refuse the combination rather than assuming a pass.
///
/// A volume set is scene state, so it does not transfer between *worlds* the way the rule dumps do.
/// It does transfer between captures of one world, because worldgen is deterministic in
/// `(seed, salt, size, build)` — [`crate::formats::runstate`] is the keyed borrow, and both files have to come
/// from one run together, which is why it resolves the directory rather than the file.
pub(crate) fn scene(ctx: &crate::stagekit::StageCtx) -> Result<Option<crate::prefab::envvolume::Scene>, String> {
    let Ok(from) = crate::formats::runstate::same_world(ctx.trace, "env_volumes.json") else {
        // No capture of this world, so the scene set is rebuilt from what the run has placed —
        // exactly what the game has at this point, since `World.AddPrefab` instantiates each prefab
        // with its colliders. Returning `None` instead would make `require_scene` call these stages
        // UNTESTABLE, which is right against a capture that lacks the dump and wrong here: the set
        // is derivable, and treating it as unknown skips a gate that rejects sites.
        return crate::stagekit::placer::scene_from_ctx(ctx).map(Some);
    };
    if let Some(note) = crate::formats::runstate::borrowed_note(ctx.trace, &from, "env volumes") {
        crate::say!("  {note}");
    }
    // `read_volumes`, not `read`: this only ever asks about deltas, and `read` also pulls
    // `env_volume_checks.json` — 187 MB in a `-Full` capture, re-read by every placer stage.
    let Some(dump) = crate::prefab::envvolume::Dump::shared_volumes(&from)? else { return Ok(None) };
    let order = i64::from(ctx.order);
    let during = dump.grows_during(order);
    if during > 0 {
        return Err(format!(
            "order {order} spawns {during} EnvironmentVolume(s) while it runs, so the volume set \
             changes inside its own site loop and a single scene cannot score it"
        ));
    }
    let scene = dump.scene_before_order(order);
    crate::say!("  {} environment volume(s) in scene at order {order}", scene.volumes.len());
    Ok(Some(scene))
}

/// Refuses a folder whose `EnvironmentVolumeCheck`s cannot be evaluated, as UNTESTABLE rather than
/// as a failure — the gate is ported, the trace simply does not carry the scene it needs.
///
/// A volume set is per-world state, so unlike the rule dumps it can only be borrowed from a capture
/// of the *same* world — see [`scene`]. When no capture of this seed, size and build was taken with
/// `MAPX_ENV_VOLUME_DUMP=1`, nothing can answer. Asserting the check passes would be a guess that
/// silently over-places.
pub(crate) fn require_scene(
    prefabs: &[Prefab],
    scene: Option<&crate::prefab::envvolume::Scene>,
) -> Result<(), String> {
    if scene.is_some() {
        return Ok(());
    }
    match prefabs.iter().find(|p| !p.env_checks.is_empty()) {
        None => Ok(()),
        Some(prefab) => Err(format!(
            "{}  {} carries an EnvironmentVolumeCheck and this trace has no env_volumes.json, so \
             the scene's volume set is unknown — recapture with MAPX_ENV_VOLUME_DUMP=1 at this \
             seed and size",
            crate::stagekit::UNTESTABLE,
            prefab.name,
        )),
    }
}

/// Refuses a folder carrying a gate the placers do not evaluate — see [`Prefab::has_unported_rules`].
pub(crate) fn require_ported(prefabs: &[Prefab]) -> Result<(), String> {
    match prefabs.iter().find(|p| p.has_unported_rules) {
        None => Ok(()),
        Some(prefab) => Err(format!("{}: carries a WaterCheck, which is not ported", prefab.name)),
    }
}

/// `SpawnFilterMode`. The serialised default is `-1`, every bit set.
pub(crate) const PIVOT_POINT: i32 = 1;
pub(crate) const TERRAIN_ANCHOR_POINTS: i32 = 2;
pub(crate) const TERRAIN_CHECK_POINTS: i32 = 4;

pub(crate) struct Prefab {
    pub(crate) id: u32,
    pub(crate) name: String,
    pub(crate) local_rotation: Quat,
    pub(crate) local_scale: Vec3,
    /// `Parameters.Priority`, or `Default` when the prefab has no `PrefabParameters`. Only
    /// `PlaceCliffsUniform` and `PlaceCliffs` read it — they re-sort the array on every site.
    pub(crate) priority: i32,
    pub(crate) decor: Vec<DecorComponent>,
    pub(crate) terrain_filters: Vec<TerrainFilter>,
    pub(crate) terrain_anchors: Vec<crate::prefab::terrainanchor::TerrainAnchor>,
    pub(crate) terrain_checks: Vec<TerrainCheck>,
    /// Applied on acceptance, not on rejection — the placers' only sequential dependency.
    pub(crate) modifiers: Vec<TerrainModifier>,
    /// A gate the stage would have to run and the port has not transcribed. No decor prefab in the
    /// game carries a `WaterCheck` — measured over all 107 in `decor.json` — so this is normally
    /// false and a true is a stop, not a warning.
    pub(crate) has_unported_rules: bool,
    /// `EnvironmentVolumeCheck` attributes. Only `cliff_coastal`/`cliff_jutting*` carry one, and it
    /// needs the scene's volume set to evaluate — see [`crate::prefab::envvolume`]. Non-empty with no scene
    /// loaded is a stop for the same reason `has_unported_rules` is.
    pub(crate) env_checks: Vec<crate::prefab::envvolume::PrefabCheck>,
    /// `DecorSocketMale`/`DecorSocketFemale` world positions, and whether the prefab overrides the
    /// stage limits. Only [`crate::stages::place_cliffs`] reads these; the other three placers have
    /// no sockets at all.
    pub(crate) socket_male: Option<Vec3>,
    pub(crate) socket_female: Option<Vec3>,
    pub(crate) has_place_cliff_parameters: bool,
}

/// `World.AddPrefab("Decor", prefab, pos, rot, scale)` for a placer's whole run.
///
/// Every stage in this family passes the same literal category, and `Placed.rot` is the raw rotation
/// the call receives, so the conversion to the `.map`'s euler form is [`crate::formats::addprefab::Added::new`]'s
/// and this is only the plumbing.
pub(crate) fn decor_claim(prefabs: &[Prefab], placed: &[Placed]) -> Vec<crate::formats::addprefab::Added> {
    placed
        .iter()
        .map(|p| crate::formats::addprefab::Added::new("Decor", prefabs[p.prefab].id, p.pos, p.rot, p.scale))
        .collect()
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Placed {
    /// Index into the `prefabs` slice, which is `Prefab.Load` order.
    pub(crate) prefab: usize,
    pub(crate) pos: Vec3,
    pub(crate) rot: Quat,
    pub(crate) scale: Vec3,
}

/// The probe's `placer-counters.json` columns, which are Harmony postfixes on `Prefab.Apply*` — so
/// these count **calls**, not sites. For `PlaceDecorUniform` the two coincide; for
/// `PlaceCliffsUniform` one site can contribute 112 `apply_terrain_filters`, which is what makes the
/// funnel a strong enough oracle to pin the orientation loop without a per-site dump.
#[derive(Default, Clone, Copy, Debug)]
pub(crate) struct Counters {
    pub(crate) sites: u64,
    pub(crate) apply_decor: u64,
    pub(crate) apply_terrain_filters: u64,
    pub(crate) apply_terrain_anchors: u64,
    pub(crate) apply_terrain_checks: u64,
    pub(crate) apply_env_volume_checks: u64,
    pub(crate) placed: u64,
}

/// The pivot roll, `if (factor * factor < threshold)` (IL `call GetFactor; dup; mul; <thr>; blt`).
/// Mono: the product is never stored, so it is compared in double, not as an f32 square.
/// See research/2026-10-01-cleanup/regime-verdicts.md.
pub(crate) fn pivot_rejects(factor: f32, threshold: f32) -> bool {
    (factor as f64 * factor as f64) < threshold as f64
}

/// A `float` local store, which is where Mono rounds — see `mono-narrows-at-locals`. Spelled rather
/// than left as an `f32` add because the grid accumulators are walked millions of times and the
/// difference is the whole point of a bit-exact port.
pub(crate) fn narrow(a: f32, b: f32) -> f32 {
    (a as f64 + b as f64) as f32
}

// `Prefab.CompareTo` and `ArrayEx.BubbleSort` live in [`crate::prefab::order`], which the monument
// placer already needed them for.

#[cfg(test)]
mod tests;

