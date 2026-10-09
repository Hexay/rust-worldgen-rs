//! `WorldSetup.ProceduralObjects` order — the order `ProcessProceduralObjects` runs its objects in.
//!
//! `ProceduralObject.Awake` appends each component as it is instantiated, and `World.AddPrefab`
//! spawns at once (`SpawnPrefab` → `prefab.Spawn`), so the list is `AddPrefab` order with each mesh
//! stage's chunks at the point its stage ran ([`crate::unity::physx::Placed::spawns_before`]), and within
//! a prefab the bake's `order`.
//!
//! Height alone would not care — its write is a max. `AddToWaterMap` rejects cells below
//! `GetHeight01`, so it sees exactly the heights registered before it:
//! - a prefab placed after `GenerateRiverMeshes` must not raise the ground under an earlier river
//!   chunk before that chunk runs.
//! - a lake's `LakeWaterBody` precedes its own `Add_To_Height` children within the prefab.

use crate::prefab::assetrules::AssetRules;
use crate::formats::bake::height_maps::{Library, Object, WaterObject};
use crate::unity::physx::Kind;
use crate::stagekit::StageCtx;

use super::height::{self, Report};
use super::spawned::Spawn;
use super::water;

#[cfg(test)]
mod tests;

enum Component<'a> {
    Height(&'a Object),
    Water(&'a WaterObject),
}

/// One prefab's components in `Awake` order. A bake without `order` puts height before water.
fn components<'a>(library: &'a Library, prefab: &str) -> Vec<Component<'a>> {
    let heights = library.objects(prefab).iter().map(|o| (o.order.unwrap_or(0), Component::Height(o)));
    let waters = library.water_objects(prefab).iter().map(|w| (w.object.order.unwrap_or(u32::MAX), Component::Water(w)));
    let mut all: Vec<_> = heights.chain(waters).collect();
    all.sort_by_key(|(order, _)| *order);
    all.into_iter().map(|(_, component)| component).collect()
}

/// Every `AddToHeightMap` into `height`, and every `AddToWaterMap` into `water` when given, in
/// registration order. Height casts are batched; a water object flushes them first.
pub(super) fn walk(
    ctx: &StageCtx,
    library: &Library,
    // `None` only with no spawns — see `halves::load_prefabs`.
    rules: Option<&AssetRules>,
    height: &mut [i16],
    mut water: Option<&mut water::Run>,
) -> Report {
    let mut report = Report::for_run(ctx);
    let mut dump = super::replay::Dump::new(ctx.debug.procobj_dump.clone());
    let mut pending = Vec::with_capacity(height::BATCH);
    let mut chunks = ctx.procedural.iter().peekable();

    for k in 0..=ctx.spawns.len() {
        while let Some(placed) = chunks.next_if(|p| p.spawns_before <= k) {
            match placed.kind {
                Kind::Height => {
                    if let Some(collider) = height::chunk(placed, &mut dump, &mut report) {
                        height::queue(ctx, &mut pending, collider, height, &mut report);
                    }
                }
                Kind::Water => {
                    if let Some(run) = water.as_deref_mut() {
                        height::flush(ctx, &mut pending, height, &mut report);
                        run.river(ctx, placed, height);
                    }
                }
            }
        }
        let Some(spawn) = ctx.spawns.get(k) else { break };
        let Some(prefab) = rules.and_then(|rules| rules.by_id(spawn.id)) else {
            if !report.unnamed.contains(&spawn.id) {
                report.unnamed.push(spawn.id);
            }
            continue;
        };
        if !library.objects(&prefab.name).is_empty() {
            report.prefabs += 1;
        }
        let placed = Spawn::of(spawn);
        for component in components(library, &prefab.name) {
            match component {
                Component::Height(object) => {
                    let posed = height::place_object(library, &placed, &prefab.name, object, &mut dump, &mut report);
                    if let Some(collider) = posed {
                        height::queue(ctx, &mut pending, collider, height, &mut report);
                    }
                }
                Component::Water(object) => {
                    if let Some(run) = water.as_deref_mut() {
                        height::flush(ctx, &mut pending, height, &mut report);
                        run.prefab(ctx, library, &placed, object, height);
                    }
                }
            }
        }
    }
    height::flush(ctx, &mut pending, height, &mut report);
    dump.finish();
    report
}
