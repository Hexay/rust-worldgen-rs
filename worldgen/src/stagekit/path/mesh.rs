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
//! float num = Width / bounds.size.x;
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
//! <!-- spec: Assembly-CSharp/PathMeshTemplate#GenerateImpl @ 4e1ac36da428 -->
//!
//! `PathMeshTemplate.GenerateImpl` stamps the source mesh once per segment. Each source vertex is
//! reduced to three numbers against the template box: a 0..1 fraction across, a height above the
//! box floor, and a 0..1 fraction along that becomes a path distance. The path point, tangent and
//! radius at that distance give a left and a right edge point, and the vertex is their lerp. The
//! order is what matters: the edges are snapped to the terrain first, the mesh offset is added
//! after the snap, and the vertex height is added after the lerp — except within 0.1 m of a
//! snapped start or end, where the lerped point is re-snapped and the vertex height is dropped.
//! The origin is subtracted last, before the optional rounding. Indices are the source triangles
//! rebased per segment.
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
    let num = list.width / size.x;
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
                let t = ((vertex.x as f64 - min.x as f64) / size.x as f64) as f32;
                let lift = vertex.y - min.y;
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

                let mut point = left.lerp(right, t);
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

