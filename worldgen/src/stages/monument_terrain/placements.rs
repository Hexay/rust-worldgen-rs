//! Which monuments this order placed, and the transform each was spawned with.

use std::path::{Path, PathBuf};

use crate::formats::addprefab::Added;
use crate::formats::json::{self, Value};
use crate::unity::quat::{quat, Quat};
use crate::stagekit::StageCtx;
use crate::unity::{v3, Vec3};
use crate::formats::snapshots::snapshot_dir;

use super::Placement;

/// The monuments this order added: `TerrainMeta.Path.Monuments` grows by append, so the `-out`
/// list is the `-in` list plus whatever `AddPrefab` spawned.
pub(super) fn added_by_this_stage(ctx: &StageCtx) -> Result<Vec<Placement>, String> {
    let before = read_landmarks(ctx.input_dir)?;
    let after = read_landmarks(&output_dir(ctx)?)?;
    if after.len() < before.len() {
        return Err(format!(
            "the -out snapshot has fewer monuments ({}) than the -in one ({})",
            after.len(),
            before.len()
        ));
    }
    // The prefix has to be the same list, or the two snapshots are not the two sides of one stage.
    if let Some(at) = (0..before.len()).find(|&i| before[i].name != after[i].name) {
        return Err(format!("monument {at} differs between the -in and -out snapshots"));
    }
    Ok(after.into_iter().skip(before.len()).collect())
}

/// The same list as [`added_by_this_stage`], derived instead of read — which is what lets a monument
/// stage run with no capture at all.
///
/// Structurally the better source (an [`Added`] carries the arguments `AddPrefab` was handed, not a
/// `Transform` readback), but the capture wins wherever one exists because every scored monument
/// row was scored through it.
///
/// The names come from the asset rules rather than the selection: [`Added`] carries the prefab id,
/// and the terrain half looks its rules up by name.
pub(super) fn from_selection(ctx: &StageCtx, added: &[Added]) -> Result<Vec<Placement>, String> {
    if !ctx.claims {
        return Err("the selection did not run, so there are no placements to apply — a monument \
                    stage with no landmarks.json needs StageCtx::claims"
            .into());
    }
    let rules = ctx.asset_rules()?;
    added
        .iter()
        .map(|added| {
            let name = rules
                .by_id(added.id)
                .map(|prefab| prefab.name.clone())
                .ok_or_else(|| format!("prefab {} is not in the asset rules", added.id))?;
            Ok(Placement {
                name,
                position: added.position,
                // `Added` stores `rotation.eulerAngles`, which is what the `.map` holds — so the
                // quaternion is rebuilt the way `AddPrefab` rebuilds it, round trip included.
                rotation: Quat::euler(added.euler.x, added.euler.y, added.euler.z),
                scale: added.scale,
            })
        })
        .collect()
}

/// Replaces each monument's `landmarks.json` transform with the one `World.SpawnPrefab` actually
/// passed `ApplyTerrainPlacements`, where the capture recorded it.
///
/// `landmarks.json` reads the transform back off the `Transform` component, and
/// `Transform.lossyScale` and `Transform.rotation` are matrix decompositions rather than the
/// arguments — one to two ulps out. See [`crate::formats::placementmatrix`] for the measurement.
///
/// Silent on a trace that has the file and covers every monument; otherwise it says which
/// monuments are still on the imprecise transform, because that is worth about a ulp of uv and a
/// green row would not distinguish the two.
pub(super) fn use_spawn_transforms(ctx: &StageCtx, placed: &mut [Placement]) -> Result<(), String> {
    // An instance that placed nothing has no transform to correct, and warning about a missing
    // capture there would put a line the reader has to dismiss on every vacuous monument row.
    if placed.is_empty() {
        return Ok(());
    }
    let total = placed.len();
    let path = crate::formats::placementmatrix::locate(ctx.trace);
    let Some(spawns) = crate::formats::placementmatrix::read(&path, ctx.order as i64)? else {
        // Derivable rather than degraded: the file records the three arguments SpawnPrefab was
        // handed, and those are recoverable from the spawn records. Only say DEGRADED for the
        // monuments that derivation could not reach.
        let missed = derive_spawn_transforms(ctx, placed.iter_mut());
        if missed.is_empty() {
            return Ok(());
        }
        // A note, not a println: the 1-2 ulp fallback scores like a rounding bug, and `verify.ps1`
        // grades a miss under a note DEGRADED rather than FAIL so it is not read as one.
        crate::runtime::degraded::note(
            "placement-matrices.json",
            "the trace root",
            &format!(
                "{} of {total} monuments matched no spawn record either, so they keep the \
                 landmarks.json transform, whose rotation and lossyScale are matrix readbacks \
                 rather than the arguments SpawnPrefab passed — 1-2 ulps of uv, measured at \
                 470/21/421 height/biome/splat bytes on mountain-1337-5000",
                missed.len(),
            ),
            "re-capture with MAPX_PLACEMENT_MATRIX set; 4500-1337-connect and 1000-12345-all2 \
             carry the file",
        );
        return Ok(());
    };
    let mut by_prefab = crate::formats::placementmatrix::by_prefab(spawns);
    let mut absent: Vec<&mut Placement> = Vec::new();
    for monument in placed.iter_mut() {
        // Drained front-first so repeated prefabs pair with the monuments in placement order.
        let spawn = by_prefab.get_mut(&monument.name).filter(|q| !q.is_empty()).map(|q| q.remove(0));
        match spawn {
            Some(spawn) => {
                monument.position = spawn.position;
                monument.rotation = spawn.rotation;
                monument.scale = spawn.scale;
            }
            None => absent.push(monument),
        }
    }
    // A scoped sibling dump (`placementmatrix::locate`) covers only its folders; the rest derive.
    let missed = derive_spawn_transforms(ctx, absent);
    if !missed.is_empty() {
        // On a current capture this means the dump was scoped too narrowly or stopped short of this
        // order; the probe's modifier hook covers prefabs with no `TerrainPlacement`.
        crate::runtime::degraded::note(
            "placement-matrices.json-records",
            "placement-matrices.json, which exists but is short",
            &format!(
                "{} of {total} monuments are neither in it nor derivable and keep the landmarks \
                 transform, worth 1-2 ulps of uv each: {}",
                missed.len(),
                missed.join(", ")
            ),
            "the dump was scoped too narrowly or stopped short of this order — re-capture this \
             order rather than widening the fallback",
        );
    }
    Ok(())
}

/// The same three arguments derived from the spawn records instead of read from the capture.
///
/// `World.AddPrefab` hands the serialiser its caller's rotation and then re-derives the one
/// `SpawnPrefab` gets as `Quaternion.Euler(rotation.eulerAngles)`; `PrefabData` stores that same
/// euler. So the quaternion the placements were applied with is recoverable exactly
/// (`placementmatrix::tests`), making `placement-matrices.json` a convenience rather than an input.
///
/// It must be the euler and NOT [`Added::rotation`]: that field is the pre-round-trip quaternion
/// the serialiser was handed, which is a different value from the one that reached the placements.
///
/// Position is the join key rather than a thing corrected — it is exact in every recording.
/// Returns the names of the monuments no spawn record reached.
fn derive_spawn_transforms<'a>(
    ctx: &StageCtx,
    placed: impl IntoIterator<Item = &'a mut Placement>,
) -> Vec<String> {
    let key = |p: Vec3| [p.x.to_bits(), p.y.to_bits(), p.z.to_bits()];
    let mut by_position: std::collections::HashMap<[u32; 3], (Vec3, Vec3)> =
        std::collections::HashMap::new();
    // This run's own calls first: under `generate` they are all there is, and where a capture is
    // also present they describe the same placements this stage is about to correct.
    for spawn in ctx.spawns.iter().filter(|spawn| spawn.category == "Monument") {
        by_position.entry(key(spawn.position)).or_insert((spawn.euler, spawn.scale));
    }
    if let Ok(added) = crate::formats::addprefab::read(ctx.trace) {
        for spawn in added.iter().filter(|spawn| spawn.category == "Monument") {
            by_position.entry(key(spawn.position)).or_insert((spawn.euler, spawn.scale));
        }
    }

    let mut missed = Vec::new();
    for monument in placed {
        let Some((euler, scale)) = by_position.get(&key(monument.position)) else {
            missed.push(monument.name.clone());
            continue;
        };
        monument.rotation = Quat::euler(euler.x, euler.y, euler.z);
        monument.scale = *scale;
    }
    missed
}

fn output_dir(ctx: &StageCtx) -> Result<PathBuf, String> {
    let snapshots = ctx.trace.join("snapshots");
    // ctx.class, not the literal: this runs for PlaceMonumentsRoadside too, whose snapshot
    // directories are named for that class and would otherwise resolve to a stage 73 orders away.
    let name = format!("{:03}-{}", ctx.order, ctx.class);
    snapshot_dir(&snapshots, &name)
        .ok_or_else(|| format!("no {name} snapshot in {}", snapshots.display()))
}

fn read_landmarks(dir: &Path) -> Result<Vec<Placement>, String> {
    let path = dir.join("landmarks.json");
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let root = json::parse(&text).map_err(|e| format!("{}: {e}", path.display()))?;

    root.get("monuments")
        .map(Value::array)
        .unwrap_or_default()
        .iter()
        .map(|entry| {
            let vector =
                |key: &str| entry.get(key).and_then(Value::vec3).map(|c| v3(c[0], c[1], c[2]));
            let rotation = entry.get("rotation").map(Value::array).unwrap_or_default();
            let at = |index: usize| rotation.get(index).and_then(Value::f32).unwrap_or_default();
            Ok(Placement {
                name: entry
                    .get("name")
                    .and_then(Value::string)
                    .ok_or("monument entry has no name")?
                    .to_string(),
                position: vector("position").ok_or("monument entry has no position")?,
                rotation: quat(at(0), at(1), at(2), at(3)),
                scale: vector("scale").unwrap_or(v3(1.0, 1.0, 1.0)),
            })
        })
        .collect()
}
