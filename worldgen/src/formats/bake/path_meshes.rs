//! The template meshes the `Generate*Meshes` stages extrude along a path — `MAPX_PATH_MESHES`, from
//! `prefabbake --write-pathmesh`.
//!
//! `GenerateRoadMeshes` holds its templates in a serialized `Mesh[]` on the component, which lives in
//! `maps.bundle`'s `BuildPlayer-Procedural Map` scene with the meshes themselves in `content.bundle`.
//! None of that is in any capture, so it is baked, like the `EnvironmentVolume` and `AddToHeightMap`
//! libraries.
//!
//! # What `PathMeshTemplate` actually reads, and what it does not
//!
//! Of everything on a `Mesh`, the extrusion needs three things:
//!
//! - `vertices` — each one's position within the template's own box decides where it lands.
//! - `triangles` — copied per segment with the vertex base added.
//! - `bounds` of the **LAST** mesh in the array, which sets `min`, `size` and the segment count.
//!
//! That last one is the trap. `srcData[srcData.Length - 1].bounds` is the lowest LOD's box, not the
//! collider's — `GenerateRoadMeshes` gives `MeshCollider.sharedMesh = item.Meshes[0]` while the
//! geometry is laid out against mesh 2. They are close but not equal here (`road_9x18_asphalt` LOD0
//! centres at y 0.0891036 against LOD2's 0.089608364), so taking the wrong one is a small uniform
//! offset that reads as a rounding fault.
//!
//! Normals, tangents and UVs are generated too and none of them reach the `.map`: the collider is
//! `outputMeshes[0]` and `AddToHeightMap` only raycasts it.

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::path::Path;

use crate::formats::bake::fields::vec3;
use crate::formats::json::{self, Value};
use crate::unity::{v3, Vec3};

pub(crate) struct Template {
    #[cfg_attr(not(test), allow(dead_code))] // read only by tests
    pub(crate) name: String,
    /// `m_LocalAABB`, centre and **half**-extent as Unity stores it.
    pub(crate) center: Vec3,
    pub(crate) extent: Vec3,
    pub(crate) vertices: Vec<Vec3>,
    pub(crate) indices: Vec<u32>,
}

impl Template {
    /// `Bounds.min` and `Bounds.size` — what `GenerateImpl` calls `min` and `size`.
    pub(crate) fn min_size(&self) -> (Vec3, Vec3) {
        (
            v3(self.center.x - self.extent.x, self.center.y - self.extent.y, self.center.z - self.extent.z),
            v3(self.extent.x * 2.0, self.extent.y * 2.0, self.extent.z * 2.0),
        )
    }
}

pub(crate) struct Library {
    /// Keyed on `"{class}.{field}"` — `GenerateRoadMeshes.RoadMeshes`. The class alone is not enough:
    /// `GenerateRiverMeshes` carries four separate mesh fields with different roles.
    fields: HashMap<String, Vec<Template>>,
}

/// The scene the procedural map generator itself lives on.
///
/// The bundle holds 25 mesh-stage components across sixteen scenes — `MonumentIsland`,
/// `ProceduralMapRail`, benchmark maps — and several carry an EMPTY mesh array. Keying on the scene
/// as well as the class is what stops a run picking up `MonumentIsland_Bradley`'s `RoadMeshes: []`
/// and generating no road mesh at all while reporting a clean read.
pub(crate) const SCENE: &str = "BuildPlayer-Procedural Map";

impl Library {
    pub(crate) fn read(path: &Path) -> Result<Library, String> {
        let text =
            std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let root = json::parse(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut fields: HashMap<String, Vec<Template>> = HashMap::new();

        for stage in root.get("stages").map(Value::array).unwrap_or_default() {
            if stage.get("scene").and_then(Value::string) != Some(SCENE) {
                continue;
            }
            let class = stage.get("class").and_then(Value::string).unwrap_or_default();
            let Some(Value::Object(map)) = stage.get("fields") else { continue };
            for (field, meshes) in map {
                let mut here = Vec::new();
                for mesh in meshes.array() {
                    let aabb_center = vec3(mesh.get("centre"));
                    let aabb_extent = vec3(mesh.get("extent"));
                    let vertices: Vec<Vec3> = mesh
                        .get("positions")
                        .map(Value::array)
                        .unwrap_or_default()
                        .iter()
                        .map(|v| vec3(Some(v)))
                        .collect();
                    let indices: Vec<u32> = mesh
                        .get("indices")
                        .map(Value::array)
                        .unwrap_or_default()
                        .iter()
                        .filter_map(Value::f32)
                        .map(|f| f as u32)
                        .collect();
                    if !indices.len().is_multiple_of(3) {
                        return Err(format!(
                            "{class}.{field} has {} indices, not whole triangles",
                            indices.len()
                        ));
                    }
                    if let Some(bad) = indices.iter().find(|i| **i as usize >= vertices.len()) {
                        return Err(format!(
                            "{class}.{field} indexes vertex {bad} past {}",
                            vertices.len()
                        ));
                    }
                    here.push(Template {
                        name: mesh.get("name").and_then(Value::string).unwrap_or_default().to_string(),
                        center: aabb_center,
                        extent: aabb_extent,
                        vertices,
                        indices,
                    });
                }
                if !here.is_empty() {
                    fields.insert(format!("{class}.{field}"), here);
                }
            }
        }
        Ok(Library { fields })
    }

    /// The templates for one field, in the order the component's array holds them — which is what
    /// decides which is `[0]` (the collider) and which is `[^1]` (the bounds).
    pub(crate) fn templates(&self, class: &str, field: &str) -> &[Template] {
        self.fields.get(&format!("{class}.{field}")).map(Vec::as_slice).unwrap_or(&[])
    }
}
