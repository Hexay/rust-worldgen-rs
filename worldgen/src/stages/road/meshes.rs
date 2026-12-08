//! `GenerateRoadMeshes` and `GenerateRailMeshes` — a template mesh extruded along every road or rail,
//! each chunk carrying an `AddToHeightMap`.
//!
//! <!-- spec: Assembly-CSharp/GenerateRoadMeshes#Process -->
//! ```csharp
//! foreach (PathList road in TerrainMeta.Path.Roads) {
//!     if (road.Hierarchy >= 2) continue;
//!     GameObject gameObject = new GameObject(road.Name);
//!     foreach (PathList.MeshObject item in road.CreateMesh(RoadMeshes, 0f, snapToTerrain: true,
//!                                                         !road.Path.Circular, !road.Path.Circular)) {
//!         GameObject obj = new GameObject("Road Mesh");
//!         obj.transform.position = item.Position;
//!         ...
//!         MeshCollider meshCollider = obj.AddComponent<MeshCollider>();
//!         meshCollider.sharedMesh = item.Meshes[0];
//!         obj.AddComponent<AddToHeightMap>();
//!         obj.SetActive(value: true);
//!     }
//! }
//! ```
//!
//! The stage writes **no layer**. Every effect on the `.map` comes later, when
//! `ProcessProceduralObjects` runs the `AddToHeightMap` each chunk carries — which is why this
//! returns objects through [`StageOut::procedural`] rather than a height map.
//!
//! # The two stages differ in five flags and nothing else
//!
//! | | roads | rails |
//! |---|---|---|
//! | gate | `Hierarchy >= 2` skipped | none |
//! | `snapToTerrain` | `true` | `false` |
//! | `snapStart` | `!Circular` | `!Circular && !Start` |
//! | `snapEnd` | `!Circular` | `!Circular && !End` |
//! | `pivotAligned` (27148878) | `false` | `true` |
//!
//! `GenerateRailMeshes` also builds a `TrainTrackSpline`, which is runtime routing state and reaches
//! no layer.
//!
//! # No eligible path, no work
//!
//! When the `foreach` body never runs, the stage builds nothing and the
//! game's boundary is byte-identical. That case claims the unchanged height map, as
//! `GenerateRiverMeshes` does with no rivers, so the runner grades it VACUOUS rather than NO CLAIM.
//! The test is on the *input* paths, not on the chunk count: a port that drops every chunk of a
//! real path must still return an empty claim and fail.

use crate::formats::bake::path_meshes::{Library, SCENE};
use crate::stagekit::path::PathList;
use crate::unity::physx;
use crate::unity::slerp;
use crate::stagekit::{StageCtx, StageOut};

#[cfg(test)]
mod tests;

pub(crate) fn road(ctx: &StageCtx) -> Result<StageOut, String> {
    run(ctx, "GenerateRoadMeshes", "RoadMeshes", "Road")
}

pub(crate) fn rail(ctx: &StageCtx) -> Result<StageOut, String> {
    run(ctx, "GenerateRailMeshes", "RailMeshes", "Rail")
}

/// Roads only: `Hierarchy >= 2` is skipped. Rails have no such gate.
fn eligible(hierarchy: i32, roads: bool) -> bool {
    !(roads && hierarchy >= 2)
}

/// Whether `Process`'s loop body runs for no path at all — see the module docs.
fn builds_nothing(paths: &[PathList], roads: bool) -> bool {
    !paths.iter().any(|list| eligible(list.hierarchy, roads))
}

fn run(ctx: &StageCtx, class: &str, field: &str, kind: &str) -> Result<StageOut, String> {
    let roads = kind == "Road";
    let paths = ctx.paths_of(kind)?;
    if builds_nothing(&paths, roads) {
        crate::say!("  {class}: {} {kind} paths, none eligible — builds nothing", paths.len());
        return Ok(StageOut { height: Some(ctx.input.height.clone()), ..StageOut::default() });
    }

    let path = ctx.inputs.bakes.path_meshes.as_deref().ok_or_else(|| {
        format!(
            "MAPX_PATH_MESHES is unset, so {class} has no template mesh — bake one with \
             `prefabbake maps.bundle --write-pathmesh out.json --content content.bundle`"
        )
    })?;
    let library = Library::read(path)?;
    let templates = library.templates(class, field);
    if templates.is_empty() {
        return Err(format!(
            "{} carries no {class}.{field} for scene {SCENE:?} — the bake read a different scene",
            path.display()
        ));
    }

    let sampler = ctx.input.sampler(slerp::Model::default(), true);
    let native = crate::terrain::native::RustNative::load(ctx.dll)?;
    let noise = crate::stagekit::terrain_carve::simplex_unsigned(&native);

    let mut objects = Vec::new();
    let mut chunks = 0usize;
    for list in &paths {
        if !eligible(list.hierarchy, roads) {
            continue;
        }
        let circular = list.path.circular;
        let (snap_start, snap_end) = if roads {
            (!circular, !circular)
        } else {
            (!circular && !list.start, !circular && !list.end)
        };
        for mesh in crate::stagekit::path::mesh::create(
            list,
            templates,
            0,
            &sampler,
            roads,
            snap_start,
            snap_end,
            // Both stages pass `scaleWidthWithLength: false` and no vertex rounding; only
            // `GenerateRiverMeshes` sets either. Rails alone pass `pivotAligned: true`.
            crate::stagekit::path::mesh::Options { pivot_aligned: !roads, ..Default::default() },
            &noise,
        ) {
            chunks += 1;
            objects.push(physx::Placed::translated(
                "Road Mesh",
                mesh.position,
                mesh.vertices,
                mesh.indices,
            ));
        }
    }
    crate::say!("  {class}: {} {kind} paths -> {chunks} mesh chunks", paths.len());

    Ok(StageOut { procedural: objects, ..StageOut::default() })
}
