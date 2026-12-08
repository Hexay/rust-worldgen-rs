//! `PlaceMonumentsOffshore` — the oil rigs, placed in a band of open water outside the terrain.
//!
//! A separate `Process` from `PlaceMonuments`, and a much smaller one: no `GetDistanceInfo`, no
//! score arithmetic beyond `priority^4`, no terrain filters, anchors or checks. What it has instead
//! is an edge-band sampler chosen by `seed % 4` **before** the two draws that use it, so the band a
//! candidate lands in is a function of the RNG state rather than of the loop index.
//!
//! ```csharp
//! for (int j = 0; j < 10; j++) {                       // ten candidate groups
//!     num = 0; a.Clear();
//!     foreach (Prefab<MonumentInfo> prefab in array5) {
//!         int num3 = (!prefab.Parameters) ? PrefabPriority.Low : (prefab.Parameters.Priority + 1);
//!         int num4 = num3 * num3 * num3 * num3;        // NOT 100000 * p^4, unlike PlaceMonuments
//!         for (int k = 0; k < 10000; k++) {
//!             switch (seed % 4) { /* west | east | south | north band */ }
//!             ...
//!             if (!CheckRadius(a, pos, DistanceBetweenMonuments)) {
//!                 prefab.ApplyDecorComponents(ref pos, ref rot, ref scale);
//!                 if ((!prefab.Component || prefab.Component.CheckPlacement(pos, rot, scale))
//!                     && prefab.ApplyEnvironmentVolumeChecks(pos, rot, scale)
//!                     && !prefab.CheckEnvironmentVolumes(pos, rot, scale, Underground | TrainTunnels))
//!                 { a.Add(item); num += num4; break; }
//!             }
//!         }
//!         if (TargetCount > 0 && a.Count >= TargetCount) break;
//!     }
//!     if (num > num2) { num2 = num; Swap(ref a, ref b); }
//! }
//! ```
//!
//! # What it writes, and what scores it
//!
//! Nothing. Neither `oilrig_1` nor `oilrig_2` carries a `TerrainPlacement` or a `TerrainModifier`,
//! so the eight-map diff sees this stage as a no-op at both sizes. The oracle is [`crate::oracle::spawndump`]: `monument/offshore` is declared by this
//! instance alone at both sizes, so attribution by folder is unambiguous.
//!
//! # The one gate that is not evaluated
//!
//! `Prefab.CheckEnvironmentVolumes` is a PhysX overlap against live scene colliders and cannot be
//! reproduced from a map snapshot (PLACEMENT-SPEC §4e). Both rigs carry `EnvironmentVolume`
//! children — 23 and 17 — so this is not vacuous, and it is stubbed to "no overlap". It can only
//! *reject*, so a wrong stub shows up as the port accepting a candidate the game walked past, which
//! moves the position rather than hiding: the spawn diff is what says whether the stub held.
//! `ApplyEnvironmentVolumeChecks` is a genuine no-op — both rigs have an empty array.

use crate::prefab::decor_component::{self, DecorComponent};
use crate::unity::gjk::Bounds;
use crate::formats::json::Value;
use crate::stagekit::monument::checkplacement::{self, LakeWaterBody};
use crate::prefab::{monument, order};
use crate::stagekit::monument::rules;
use crate::unity::quat::{quat, Quat};
use crate::unity::slerp;
use crate::formats::spawns::Spawned;
use crate::stagekit::{SpawnClaim, StageCtx, StageOut};
use crate::unity::{v3, Vec3};

mod bands;

use bands::Bands;

struct Prefab {
    id: u32,
    name: String,
    rank: order::Rank,
    /// `num3` — the dump's `priority`, already `Parameters ? Priority + 1 : Low`.
    priority: i32,
    bounds: Bounds,
    tier: i32,
    lake: Option<LakeWaterBody>,
    decor: Vec<DecorComponent>,
    local_rotation: Quat,
    local_scale: Vec3,
}

#[derive(Clone)]
struct Spawn {
    index: usize,
    position: Vec3,
    rotation: Quat,
    scale: Vec3,
}

pub(crate) fn run(ctx: &StageCtx) -> Result<StageOut, String> {
    let field = |key: &str, fallback: i32| {
        ctx.fields.get(key).and_then(Value::i64).unwrap_or(fallback as i64) as i32
    };
    let folders: Vec<String> = ctx
        .fields
        .get("ResourceFolder")
        .and_then(Value::string)
        .unwrap_or_default()
        .split(',')
        .map(|f| f.trim().trim_matches('/').to_lowercase())
        .filter(|f| !f.is_empty())
        .collect();
    if folders.is_empty() {
        return Err("PlaceMonumentsOffshore has no ResourceFolder".to_string());
    }

    let world_size = ctx.terrain.size as i32;
    let claim = |spawned: Vec<Spawned>| {
        Ok(StageOut {
            prefabs: Some(SpawnClaim { folders: folders.clone(), spawned }),
            ..Default::default()
        })
    };
    // The stage-level gate, before any prefab is loaded — so it draws nothing either.
    if world_size < field("MinWorldSize", 0) {
        return claim(Vec::new());
    }

    let mut seed = ctx.seed;
    let mut loaded: Vec<Vec<usize>> = Vec::new();
    let mut prefabs: Vec<Prefab> = Vec::new();
    for folder in &folders {
        let mut slots = Vec::new();
        for entry in rules::read_allowed(ctx.trace, ctx.inputs, folder)? {
            let dumped = monument::one(&entry)?;
            // A folder listing the same prefab twice is two slots in the array, not one.
            for _ in 0..dumped.count.unwrap_or(1) {
                slots.push(prefabs.len());
            }
            prefabs.push(read_prefab(&dumped, &entry)?);
        }
        loaded.push(slots);
    }
    if prefabs.is_empty() {
        return claim(Vec::new());
    }
    let arranged = order::arrange(&mut loaded, &mut seed, |slot| prefabs[*slot].rank);

    let sampler = ctx.input.sampler(slerp::Model::default(), true);
    let bands = Bands::new(ctx.terrain, field("MinDistanceFromTerrain", 100), field("MaxDistanceFromTerrain", 500));
    let separation = field("DistanceBetweenMonuments", 500) as f32;
    let target = field("TargetCount", 0);

    let mut best: Vec<Spawn> = Vec::new();
    let mut best_total = 0i32;
    for _ in 0..10 {
        let mut group: Vec<Spawn> = Vec::new();
        let mut total = 0i32;
        for &slot in &arranged {
            let prefab = &prefabs[slot];
            let base = prefab.priority * prefab.priority * prefab.priority * prefab.priority;
            for _ in 0..10000 {
                let (x, z) = bands.draw(&mut seed);
                let height = sampler.get_height(v3(x, 0.0, z));
                let mut pos = v3(x, height, z);
                let mut rot = prefab.local_rotation;
                let mut scale = prefab.local_scale;
                if too_close(&group, pos, separation) {
                    continue;
                }
                decor_component::apply(
                    &prefab.decor,
                    &sampler,
                    ctx.world_seed,
                    &mut pos,
                    &mut rot,
                    &mut scale,
                    &mut decor_component::no_trace(),
                );
                if !checkplacement::check_placement(
                    &sampler,
                    prefab.bounds,
                    prefab.tier,
                    prefab.lake,
                    pos,
                    rot,
                    scale,
                ) {
                    continue;
                }
                // `ApplyEnvironmentVolumeChecks` (empty array -> true) and the PhysX
                // `CheckEnvironmentVolumes` (stubbed to no overlap) — see the module header.
                group.push(Spawn { index: slot, position: pos, rotation: rot, scale });
                total += base;
                break;
            }
            if target > 0 && group.len() as i32 >= target {
                break;
            }
        }
        // Strict `>`, so the first group wins a tie against every later one.
        if total > best_total {
            best_total = total;
            best = group;
        }
    }

    // `World.AddPrefab` re-derives the rotation before spawning:
    //     rotation = Quaternion.Euler(rotation.eulerAngles);
    // `euler_angles` is the ZXY arm of `QuaternionScripting::ToEuler` read out of the server's
    // UnityPlayer, so it covers any rotation, not only the pure yaw `DecorRotate` produces here.
    let spawned = best
        .iter()
        .map(|spawn| {
            let prefab = &prefabs[spawn.index];
            let euler = spawn.rotation.euler_angles();
            let rotation = Quat::euler(euler.x, euler.y, euler.z);
            Spawned {
                id: prefab.id,
                name: prefab.name.clone(),
                position: spawn.position,
                rotation,
                scale: spawn.scale,
            }
        })
        .collect();

    // The other half of the same call, with the rotation as `Serialization.AddPrefab` recorded it —
    // i.e. before the round trip above, not after. See `crate::formats::addprefab`.
    let added = best
        .iter()
        .map(|spawn| {
            crate::formats::addprefab::Added::new(
                "Monument",
                prefabs[spawn.index].id,
                spawn.position,
                spawn.rotation,
                spawn.scale,
            )
        })
        .collect();

    Ok(StageOut {
        prefabs: Some(SpawnClaim { folders, spawned }),
        added,
        ..Default::default()
    })
}

/// `CheckRadius` — true when `pos` is inside `radius` of anything already accepted.
fn too_close(spawns: &[Spawn], pos: Vec3, radius: f32) -> bool {
    let limit = (radius as f64 * radius as f64) as f32;
    spawns.iter().any(|spawn| {
        let d = spawn.position - pos;
        let sqr = (d.x as f64 * d.x as f64 + d.y as f64 * d.y as f64 + d.z as f64 * d.z as f64) as f32;
        sqr < limit
    })
}

fn read_prefab(dumped: &monument::MonumentPrefab, entry: &Value) -> Result<Prefab, String> {
    let vec3 = |c: [f32; 3]| v3(c[0], c[1], c[2]);
    Ok(Prefab {
        id: dumped.id,
        name: entry.get("name").and_then(Value::string).unwrap_or_default().to_lowercase(),
        rank: dumped.rank,
        priority: dumped.priority,
        bounds: Bounds::from_size(vec3(dumped.bounds_center), vec3(dumped.bounds_size)),
        tier: dumped.tier,
        lake: dumped.lake_min_water_level.map(|level| LakeWaterBody { min_water_level: level }),
        decor: decor_component::read(&dumped.rules["decorComponents"])?,
        local_rotation: quat(
            dumped.local_rotation[0],
            dumped.local_rotation[1],
            dumped.local_rotation[2],
            dumped.local_rotation[3],
        ),
        local_scale: vec3(dumped.local_scale),
    })
}

#[cfg(test)]
mod tests;
