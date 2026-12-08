//! `PathList.CreateMeshTemplates` and `PathMeshTemplate.GenerateImpl` — a template mesh extruded
//! along a path spline.
//!
//! The three `Generate*Meshes` stages all go through this; they differ only in which template array
//! they pass and which flags they set. The output that reaches the `.map` is one `MeshCollider` per
//! template, which `AddToHeightMap` then raycasts — so only **positions and indices** are built here.
//! Normals, tangents and UVs are computed by the game and read by nothing the port models.
//!
//! <!-- spec: Assembly-CSharp/PathList#CreateMeshTemplates -->
//! ```csharp
//! Bounds bounds = meshes[^1].bounds;
//! float num = (pivotAligned ? 1f : (Width / bounds.size.x));
//! int num2 = (int)(Path.Length / (num * bounds.size.z));
//! int num3 = 5;
//! float num4 = Path.Length / (float)num2;
//! for (int j = 0; j < num2; j += num3) {
//!     float distance = (float)j * num4 + 0.5f * (float)num3 * num4;
//!     Vector3 vector = (Spline ? Path.GetPointCubicHermite(distance) : Path.GetPoint(distance));
//!     int segmentCount = Math.Min(num3, num2 - j);
//!     ... new PathMeshTemplate { Position = vector, origin = vector, stepIndex = j,
//!                                segmentCount = segmentCount, stepSize = num4, ... }
//! }
//! ```
//!
//! <!-- spec: Assembly-CSharp/PathMeshTemplate#GenerateImpl -->
//! ```csharp
//! for (int j = 0; j < segmentCount; j++) {
//!     float num4 = (float)(stepIndex + j) * stepSize;
//!     for (int k = 0; k < num; k++) {
//!         Vector3 vector = data.vertices[k];
//!         float t = (pivotAligned ? (0.5f + vector.x / PathList.Width) : ((vector.x - min.x) / size.x));
//!         float num7 = (pivotAligned ? vector.y : (vector.y - min.y));
//!         float num8 = (vector.z - min.z) / size.z;
//!         float num9 = num4 + num8 * stepSize;
//!         Vector3 obj = (Spline ? GetPointCubicHermite(num9) : GetPoint(num9));
//!         Vector3 tangent = GetTangent(num9);
//!         Vector3 normalized = tangent.XZ3D().normalized;
//!         Vector3 vector3 = rot90 * normalized;
//!         Vector3 vector4 = Vector3.Cross(tangent, vector3);
//!         float radius = GetRadius(num9, Path.Length, baseRadius, randomScale, scaleWidthWithLength);
//!         Vector3 vector5 = obj - vector3 * radius;
//!         Vector3 vector6 = obj + vector3 * radius;
//!         if (snapToTerrain) { vector5.y = heightmap.GetHeight(vector5);
//!                              vector6.y = heightmap.GetHeight(vector6); }
//!         vector5 += vector4 * meshOffset;
//!         vector6 += vector4 * meshOffset;
//!         vector = (pivotAligned ? Vector3.LerpUnclamped(vector5, vector6, t) : Vector3.Lerp(vector5, vector6, t));
//!         if ((snapStartToTerrain && num9 < 0.1f) || (snapEndToTerrain && num9 > Path.Length - 0.1f))
//!             vector.y = heightmap.GetHeight(vector);
//!         else vector.y += num7;
//!         vector -= origin;
//!         ...
//!     }
//!     for (int l = 0; l < num2; l++) nativeArray[num6 + l] = (ushort)(num5 + data.triangles[l]);
//! }
//! ```
//!
//! # Two things that are not the obvious reading
//!
//! **`bounds` is the LAST template's, not the collider's.** `GenerateRoadMeshes` sets
//! `sharedMesh = item.Meshes[0]` while `min`/`size`/`num2` all come from `srcData[^1]`. For
//! `road_9x18_asphalt` the two differ in the third decimal, so using mesh 0's box is a small uniform
//! offset — the kind that reads as an arithmetic residual rather than as a wrong input.
//!
//! **The vertices come out RELATIVE to `origin`**, which is the template's `Position` and becomes the
//! GameObject's `transform.position`. So the world matrix of the resulting collider is a pure
//! translation by `Position`, and `AddToHeightMap` queries through that.

#[cfg(test)]
mod tests;

use crate::stagekit::path::{get_radius, PathList};
use crate::formats::bake::path_meshes::Template;
use crate::terrain::sample::Sampler;
use crate::unity::slerp;
use crate::unity::quat::rot90;
use crate::unity::{v3, Vec3};

/// The two `CreateMesh` arguments that are not flags, defaulted for the road and rail stages.
///
/// `topAligned` is the third and is `false` at every call site in the corpus, so it is not modelled —
/// a stage that needs it would have to add it rather than silently get `false`.
#[derive(Default, Clone, Copy)]
pub(crate) struct Options {
    /// `GenerateRiverMeshes` only. Feeds `GetRadius`, where it turns the width into a function of
    /// distance along the path — a river widens downstream.
    pub(crate) scale_width_with_length: bool,
    /// `Math.Round(v, n)` on each component, `n = 4` for rivers and `0` (off) everywhere else.
    /// **Applied after the origin subtraction**, so it quantises the chunk-local position.
    pub(crate) round_vertices: i32,
    /// `GenerateRailMeshes` only (new in 27148878): the template keeps its own width and pivot
    /// height instead of being stretched to `Width` and lifted off its box's floor.
    pub(crate) pivot_aligned: bool,
}

/// One `PathMeshTemplate` after `Generate` — the collider mesh and where it sits.
pub(crate) struct MeshObject {
    /// `transform.position`, and `origin` — the vertices are relative to it.
    pub(crate) position: Vec3,
    pub(crate) vertices: Vec<Vec3>,
    pub(crate) indices: Vec<u32>,
}

/// `PathList.CreateMeshTemplates` followed by `Generate` on each, for the collider LOD only.
///
/// `lod` is which template the caller will hand to the `MeshCollider` — 0 for every stage here. The
/// box always comes from the last one regardless, which is the whole point of taking both.
pub(crate) fn create(
    list: &PathList,
    templates: &[Template],
    lod: usize,
    sampler: &Sampler,
    snap_to_terrain: bool,
    snap_start: bool,
    snap_end: bool,
    options: Options,
    // `NativeNoise.Simplex1D * 0.5 + 1.0`, the same ride `adjust::stamp_topology` builds. **Not
    // optional even when `RandomScale` is 0**: `GetRadius` returns `lerp(r, r * randomScale, noise)`
    // and evaluates the noise unconditionally, so a stub returning a constant gives `lerp(r, 0, c)`
    // — a uniformly scaled road, not the same road.
    noise: &dyn Fn(f32) -> f32,
) -> Vec<MeshObject> {
    let mut out = Vec::new();
    if templates.is_empty() || lod >= templates.len() {
        return out;
    }
    let (min, size) = templates[templates.len() - 1].min_size();
    let source = &templates[lod];

    // Managed C#: every multi-operation expression below evaluates in `double` and rounds once, at
    // its store — the rule `stagekit/path.rs` follows. Vector3 operators are calls and round per operation.
    let num = if options.pivot_aligned { 1.0 } else { list.width / size.x };
    // `(int)` truncation of a float quotient, and a zero here would divide by zero below — the game
    // would throw, so a path too short for one segment produces nothing rather than a guess.
    let num2 = (list.path.length as f64 / (num as f64 * size.z as f64)) as i32;
    if num2 <= 0 {
        return out;
    }
    let num3 = 5i32;
    let num4 = list.path.length / num2 as f32;
    let base_radius = list.width * 0.5;

    let mut j = 0i32;
    while j < num2 {
        let distance = (j as f64 * num4 as f64 + 0.5 * num3 as f64 * num4 as f64) as f32;
        let origin = point_at(list, distance);
        let segment_count = num3.min(num2 - j);

        let mut vertices = Vec::with_capacity(segment_count as usize * source.vertices.len());
        let mut indices = Vec::with_capacity(segment_count as usize * source.indices.len());
        for segment in 0..segment_count {
            let base = (j + segment) as f32 * num4;
            let vertex_base = vertices.len() as u32;
            for vertex in &source.vertices {
                let (t, lift) = if options.pivot_aligned {
                    ((0.5 + vertex.x as f64 / list.width as f64) as f32, vertex.y)
                } else {
                    (((vertex.x as f64 - min.x as f64) / size.x as f64) as f32, vertex.y - min.y)
                };
                let along = ((vertex.z as f64 - min.z as f64) / size.z as f64) as f32;
                let at = (base as f64 + along as f64 * num4 as f64) as f32;

                let centre = point_at(list, at);
                let tangent = list.path.get_tangent(at, slerp::Model::default());
                let normalized = tangent.xz3d().normalized();
                let side = rot90().rotate(normalized);
                let up = tangent.cross(side);
                let radius = get_radius(
                    at,
                    list.path.length,
                    base_radius,
                    list.random_scale,
                    options.scale_width_with_length,
                    noise,
                );

                let mut left = centre - side * radius;
                let mut right = centre + side * radius;
                if snap_to_terrain {
                    left.y = sampler.get_height(left);
                    right.y = sampler.get_height(right);
                }
                left = left + up * list.mesh_offset;
                right = right + up * list.mesh_offset;

                let mut point =
                    if options.pivot_aligned { left.lerp_unclamped(right, t) } else { left.lerp(right, t) };
                if (snap_start && at < 0.1) || (snap_end && at > list.path.length - 0.1) {
                    point.y = sampler.get_height(point);
                } else {
                    point.y += lift;
                }
                let mut point = point - origin;
                if options.round_vertices > 0 {
                    point = v3(
                        round(point.x, options.round_vertices),
                        round(point.y, options.round_vertices),
                        round(point.z, options.round_vertices),
                    );
                }
                vertices.push(point);
            }
            indices.extend(source.indices.iter().map(|i| vertex_base + i));
        }
        out.push(MeshObject { position: origin, vertices, indices });
        j += num3;
    }
    out
}

fn point_at(list: &PathList, distance: f32) -> Vec3 {
    if list.spline {
        list.path.get_point_cubic_hermite(distance)
    } else {
        list.path.get_point(distance)
    }
}

/// `(float)Math.Round((double)value, digits)`.
///
/// **Banker's rounding.** .NET's `Math.Round(double, int)` defaults to `MidpointRounding.ToEven`, so
/// a value exactly halfway goes to the even digit — `0.00005` rounds to `0.0000`, not `0.0001`.
/// Rust's `f64::round` is half-away-from-zero and would differ on every such midpoint. The float
/// widens to a double first, which is what the cast in the C# does.
fn round(value: f32, digits: i32) -> f32 {
    let scale = 10f64.powi(digits);
    let scaled = value as f64 * scale;
    let floor = scaled.floor();
    let diff = scaled - floor;
    let rounded = if diff > 0.5 {
        floor + 1.0
    } else if diff < 0.5 {
        floor
    } else if (floor as i64) % 2 == 0 {
        floor
    } else {
        floor + 1.0
    };
    (rounded / scale) as f32
}

