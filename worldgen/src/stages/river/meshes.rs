//! `GenerateRiverMeshes` — the river mesh chunks, each carrying an `AddToWaterMap`.
//!
//! <!-- spec: Assembly-CSharp/GenerateRiverMeshes#Process -->
//! ```csharp
//! RiverMeshes = new Mesh[1] { RiverMesh };
//! foreach (PathList river in TerrainMeta.Path.Rivers) {
//!     List<PathList.MeshObject> list = river.CreateMesh(RiverMeshes, 0.1f, snapToTerrain: false,
//!         !river.Path.Circular, !river.Path.Circular, scaleWidthWithLength: true,
//!         topAligned: false, 4);
//!     ... obj.AddComponent<WaterBody>(); waterBody.Type = WaterBodyType.River;
//!         obj.AddComponent<AddToWaterMap>(); obj.SetActive(value: true);
//! }
//! ```
//!
//! **`RiverMeshes` is overwritten with `RiverMesh` alone**, so the array on the component is dead and
//! the extrusion runs against a single template — which is therefore also `srcData[^1]`, the one the
//! box comes from. Unlike the road stage there is no LOD distinction to get wrong here.
//!
//! Three arguments differ from the road stage and all three reach the geometry:
//! `scaleWidthWithLength: true` makes `GetRadius` widen the river downstream, `roundVertices: 4`
//! quantises each vertex, and `snapToTerrain: false` leaves the mesh riding its own spline rather
//! than the terrain. `normalSmoothing: 0.1` touches only normals, which reach no layer.
//!
//! Size 1000 has no rivers, so a green run there exercises nothing; only 4500 scores this.

use crate::formats::bake::path_meshes::{Library, SCENE};
use crate::stagekit::path::mesh::Options;
use crate::unity::physx;
use crate::unity::slerp;
use crate::stagekit::{RiversSeen, StageCtx, StageOut};

/// What this stage sees, for the later stages that raycast its colliders — see `Handoff::rivers`.
pub(crate) fn seen(ctx: &StageCtx) -> Result<RiversSeen, String> {
    Ok(RiversSeen { rivers: ctx.paths_of("River")?, height: ctx.input.height.clone() })
}

pub(crate) fn run(ctx: &StageCtx) -> Result<StageOut, String> {
    let rivers = ctx.paths_of("River")?;
    if rivers.is_empty() {
        // A world with no rivers is the common case at size 1000, and the stage genuinely does
        // nothing there. Claimed, not skipped — see `wire_meshes` for why the distinction matters.
        crate::say!("  GenerateRiverMeshes: no rivers");
        return Ok(StageOut {
            height: Some(ctx.input.height.clone()),
            ..StageOut::default()
        });
    }

    let path = ctx.inputs.bakes.path_meshes.as_deref().ok_or_else(|| {
        "MAPX_PATH_MESHES is unset, so GenerateRiverMeshes has no template mesh".to_string()
    })?;
    let library = Library::read(path)?;
    // `RiverMesh`, the single-element field — NOT `RiverMeshes`, which `Process` overwrites before
    // reading. Keying on the dead field would read an empty array and generate nothing.
    let templates = library.templates("GenerateRiverMeshes", "RiverMesh");
    if templates.is_empty() {
        return Err(format!(
            "{} carries no GenerateRiverMeshes.RiverMesh for scene {SCENE:?}",
            path.display()
        ));
    }

    let sampler = ctx.input.sampler(slerp::Model::default(), true);
    let native = crate::terrain::native::RustNative::load(ctx.dll)?;
    let noise = crate::stagekit::terrain_carve::simplex_unsigned(&native);

    let mut objects = Vec::new();
    for list in &rivers {
        let circular = list.path.circular;
        for mesh in crate::stagekit::path::mesh::create(
            list,
            templates,
            0,
            &sampler,
            false,
            !circular,
            !circular,
            Options { scale_width_with_length: true, round_vertices: 4, pivot_aligned: false },
            &noise,
        ) {
            objects.push(physx::Placed::water(
                "River Mesh",
                mesh.position,
                mesh.vertices,
                mesh.indices,
            ));
        }
    }
    crate::say!("  GenerateRiverMeshes: {} rivers -> {} mesh chunks", rivers.len(), objects.len());

    Ok(StageOut { procedural: objects, ..StageOut::default() })
}
