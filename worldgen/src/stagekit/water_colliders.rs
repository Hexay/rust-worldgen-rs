//! `WaterLevel.RaycastWaterColliders` — the layer-4 raycast `GenerateRoadTerrain` and
//! `GenerateRailTerrain` use to seat a path node over water.
//!
//! ```text
//! Physics.Raycast(pos.WithY(TerrainMeta.Max.y), Vector3.down, out hit, TerrainMeta.Size.y, 16)
//!     ? hit.point.y : WaterSystem.OceanLevel
//! ```
//!
//! Layer 4 is "Water", and by the time either stage runs the only layer-4 colliders in the scene
//! are the river meshes `GenerateRiverMeshes` spawned at order 31: one `MeshCollider` per
//! `PathList.CreateMesh` chunk, built by extruding the authored `river_mesh_LOD2` along each river
//! spline. So the answer is scene geometry, and this module rebuilds it — the extrusion in
//! [`extrude`], the ray-triangle test in [`WaterColliders::raycast`].
//!
//! The authored mesh is a 4x5 vertex sheet 9 m wide and 18 m long whose y wanders over 0.244 m;
//! a flat "spline y + MeshOffset" stand-in is not equivalent. The extrusion places the sheet's
//! *bounds minimum* at `spline(d) ± side * radius + up * MeshOffset` and then lifts each vertex by
//! its own height above that minimum.
//!
//! The mesh is built from the rivers **as they stood at order 31**, not at the calling stage's own
//! boundary — see [`build`].
//!
//! Nothing here is fitted, and the output is sensitive well below a millimetre. `num9 = num4 +
//! num8 * stepSize` is a **float local**, so the product stays wide inside the sum and narrows once;
//! spelled in f32 it rounds twice.

use crate::formats::snapshots::snapshot_dir;
use crate::stagekit::path::{get_radius, PathList};
use crate::terrain::sample::Sampler;
use crate::stagekit::StageCtx;
use crate::stagekit::terrain_carve::OCEAN_LEVEL;
use crate::terrain::Terrain;
use crate::unity::{v3, Vec3};
use crate::{terrain::maps, terrain::native, unity::quat, unity::slerp};

mod raycast;

/// `river_mesh_LOD2`, class 43 in `content.bundle`, path id -6066504221339882110. 20 vertices,
/// 24 triangles. Decoded with `rustmap-assets`; the decode is confirmed by `m_LocalAABB`, whose
/// min/max reproduce the extremes below exactly.
///
/// A second object of the same name sits in the same bundle with every coordinate within 2e-6 of
/// these. Which one the component references is not recoverable (the script type tree is stripped,
/// so the `PPtr` cannot be followed), but swapping them leaves both stages' output byte-identical.
#[rustfmt::skip]
const VERTICES: [[f32; 3]; 20] = [
    [-1.5e0, -2.0430552e-2, 1.8e1],
    [-4.5e0, 1.3370895e-1, 1.35e1],
    [-4.5e0, 5.623075e-2, 1.8e1],
    [-1.5e0, -3.3423066e-2, 1.35e1],
    [1.5e0, -2.7754877e-2, 1.8e1],
    [-4.5e0, 1.8397117e-2, 9e0],
    [1.5e0, 1.27125615e-2, 1.35e1],
    [4.5e0, 5.931308e-2, 1.8e1],
    [4.4999995e0, 1.75801e-1, 1.35e1],
    [-1.5e0, 1.8442893e-2, 9e0],
    [-4.4999995e0, 1.3619727e-1, 4.5e0],
    [1.5e0, 8.1096396e-2, 9e0],
    [4.5e0, 9.279842e-3, 9e0],
    [-1.5e0, -6.831174e-2, 4.5000005e0],
    [-4.5e0, 5.623234e-2, 9.628358e-7],
    [-1.4999996e0, -2.0428993e-2, 9.5034596e-7],
    [1.5e0, 1.0047589e-1, 4.5000005e0],
    [4.5e0, 1.0361164e-1, 4.5000005e0],
    [1.5e0, -2.7752733e-2, 9.491528e-7],
    [4.5e0, 5.9307598e-2, 9.633368e-7],
];

#[rustfmt::skip]
const TRIANGLES: [[u16; 3]; 24] = [
    [0, 1, 2], [0, 3, 1], [4, 3, 0], [3, 5, 1], [4, 6, 3], [7, 6, 4],
    [7, 8, 6], [3, 9, 5], [6, 9, 3], [9, 10, 5], [8, 11, 6], [6, 11, 9],
    [8, 12, 11], [9, 13, 10], [11, 13, 9], [13, 14, 10], [13, 15, 14], [12, 16, 11],
    [11, 16, 13], [16, 15, 13], [12, 17, 16], [16, 18, 15], [17, 18, 16], [17, 19, 18],
];

/// `m_LocalAABB`. `Bounds.min` is `centre - extents` and `Bounds.size` is `extents * 2`, both in
/// f32, so they are spelled that way rather than as the literals they happen to equal.
const AABB_CENTRE: [f32; 3] = [0.0, 0.053744625, 9.0];
const AABB_EXTENT: [f32; 3] = [4.5, 0.122056365, 9.0];

/// `GenerateRiverMeshes.NormalSmoothing`/`SnapToTerrain` and the `CreateMesh` call's literals.
/// Only `SCALE_WIDTH_WITH_LENGTH` and `ROUND_VERTICES` reach a vertex position.
const SNAP_TO_TERRAIN: bool = false;
const SCALE_WIDTH_WITH_LENGTH: bool = true;
const TOP_ALIGNED: bool = false;
const ROUND_VERTICES: i32 = 4;
/// `CreateMeshTemplates`' `num3` — how many 1-mesh segments share one chunk origin.
const SEGMENTS_PER_CHUNK: usize = 5;

/// Side of a bucket in the XZ lookup grid, in metres. The extruded sheet is 18 m long and at most
/// a few tens of metres wide, so a bucket this size holds a handful of triangles.
const CELL: f32 = 16.0;

/// Every layer-4 triangle in the world, with an XZ bucket index over them.
pub(crate) struct WaterColliders {
    mesh: Mesh,
    top: f32,
    depth: f32,
    origin_x: f32,
    origin_z: f32,
    nx: usize,
    nz: usize,
    buckets: Vec<Vec<u32>>,
}

/// The `River Mesh` colliders: one chunk per `MeshObject`, its vertices local to the chunk's
/// `GameObject` (at `origin`, identity rotation), which is the frame PhysX raycasts in.
#[derive(Default)]
pub(super) struct Mesh {
    /// Mesh-local vertices.
    local: Vec<Vec3>,
    tris: Vec<[u32; 3]>,
    /// The chunk each triangle belongs to.
    tri_chunk: Vec<u32>,
    /// Per chunk: the `GameObject` position and the cooked mesh's `geomEpsilon`.
    chunks: Vec<(Vec3, f32)>,
}

impl Mesh {
    /// One chunk at `origin` with these mesh-local vertices.
    pub(super) fn push_chunk(&mut self, origin: Vec3, local: &[Vec3], tris: impl IntoIterator<Item = [u32; 3]>) {
        let first = self.local.len() as u32;
        let chunk = self.chunks.len() as u32;
        // `MeshBuilder::computeLocalBounds`: the largest |coordinate| of the local AABB, times 2^-22.
        let extent = local.iter().flat_map(|v| [v.x.abs(), v.y.abs(), v.z.abs()]).fold(0.0f32, f32::max);
        self.chunks.push((origin, extent * (2.0f32).powi(-22)));
        self.local.extend_from_slice(local);
        for t in tris {
            self.tris.push([first + t[0], first + t[1], first + t[2]]);
            self.tri_chunk.push(chunk);
        }
    }
}

/// The river meshes as they stood when `GenerateRiverMeshes` built them.
///
/// `rivers` and `height` must both come from **order 31's** `-in` boundary, not from the calling
/// stage's: the colliders are baked once at order 31 and never rebuilt, so a later boundary's
/// rivers would describe geometry that never existed. `height` is only read where a river's first
/// or last cross-section snaps to the terrain, which is two rings of 20 vertices per river.
pub(crate) fn build(
    terrain: &Terrain,
    rivers: &[PathList],
    height: &Sampler,
    noise: &dyn Fn(f32) -> f32,
    slerp: slerp::Model,
) -> WaterColliders {
    let mut mesh = Mesh::default();
    for river in rivers {
        extrude(river, height, noise, slerp, &mut mesh);
    }
    WaterColliders::index(terrain, mesh)
}

/// [`build`] against the trace, resolving order 31's boundary for itself.
///
/// This is the same move `GenerateErosionSplat` makes and for the same reason: the input is not the
/// calling stage's own boundary, and no snapshot at that boundary can stand in for it. Here it is
/// worse than a quantisation problem — the colliders are not in any snapshot at all, at any order.
///
/// A world with no rivers gives [`WaterColliders::empty`]: layer 4 is then empty and every raycast
/// returns the ocean level, which is exactly the game's behaviour at size 1000.
///
/// With no `GenerateRiverMeshes` snapshot — every `generate` run — the input comes from what that
/// stage saw earlier in this walk instead — see `Handoff::rivers`. Returning empty there would be silently wrong: rail nodes on
/// river topology raycast these and would come back at ocean level.
pub(crate) fn from_trace(ctx: &StageCtx) -> Result<WaterColliders, String> {
    let snapshots = ctx.trace.join("snapshots");
    let (rivers, height) = match snapshot_dir(&snapshots, "GenerateRiverMeshes-in") {
        Some(dir) => (
            crate::stagekit::path::dump::read_lists(&dir, "River")?,
            maps::read_i16(&dir.join("height.bin")).map_err(|e| format!("{e}"))?,
        ),
        // A capture that did not snapshot this boundary: unchanged, and still silent.
        None if snapshots.is_dir() => return Ok(WaterColliders::empty()),
        None => ctx.handoff.rivers.clone().map(|seen| (seen.rivers, seen.height)).ok_or_else(|| {
            "no GenerateRiverMeshes snapshot and no GenerateRiverMeshes earlier in this walk, so the \
             river colliders this stage raycasts cannot be built"
                .to_string()
        })?,
    };
    if rivers.is_empty() {
        return Ok(WaterColliders::empty());
    }
    let sampler = Sampler {
        terrain: ctx.terrain,
        height: &height,
        topology: &ctx.input.topology,
        biome: &ctx.input.biome,
        splat: &ctx.input.splat,
        placement: None,
        slerp: slerp::Model::default(),
        wide_normals: false,
        disc: Default::default(),
    };
    let native = native::RustNative::load(ctx.dll)?;
    let noise = crate::stagekit::terrain_carve::simplex_unsigned(&native);
    Ok(build(ctx.terrain, &rivers, &sampler, &noise, slerp::Model::default()))
}

/// `PathList.CreateMesh` for one river, i.e. `CreateMeshTemplates` followed by
/// `PathMeshTemplate.GenerateImpl` on each template.
///
/// Every template subtracts its own chunk origin from each vertex and the `GameObject` carrying the
/// collider is placed at that origin; the vertices are kept local, as the collider holds them.
/// `roundVertices` quantises the *local* coordinate, which is a different grid for every chunk.
fn extrude(
    list: &PathList,
    height: &Sampler,
    noise: &dyn Fn(f32) -> f32,
    slerp: slerp::Model,
    mesh: &mut Mesh,
) {
    let path = &list.path;
    let length = path.length;
    let min = v3(
        AABB_CENTRE[0] - AABB_EXTENT[0],
        AABB_CENTRE[1] - AABB_EXTENT[1],
        AABB_CENTRE[2] - AABB_EXTENT[2],
    );
    let size = v3(AABB_EXTENT[0] * 2.0, AABB_EXTENT[1] * 2.0, AABB_EXTENT[2] * 2.0);

    // `num` is a float local, but the quotient it feeds is cast straight to int with no local in
    // between — so the product and the division stay wide. See BIT-EXACT-METHOD on the four points
    // at which Mono narrows.
    let scale = list.width / size.x;
    let count = (length as f64 / (scale as f64 * size.z as f64)) as i32;
    if count <= 0 {
        return;
    }
    let step = length / count as f32;
    let base_radius = list.width * 0.5;
    let snap_start = !path.circular;
    let snap_end = !path.circular;

    let mut chunk = 0usize;
    while chunk < count as usize {
        let distance = (chunk as f64 * step as f64
            + 0.5 * SEGMENTS_PER_CHUNK as f64 * step as f64) as f32;
        let origin = sample(path, list.spline, distance);
        let segments = SEGMENTS_PER_CHUNK.min(count as usize - chunk);
        let mut local: Vec<Vec3> = Vec::with_capacity(segments * VERTICES.len());
        let mut tris: Vec<[u32; 3]> = Vec::with_capacity(segments * TRIANGLES.len());
        for segment in 0..segments {
            let along = (chunk + segment) as f32 * step;
            let first = local.len() as u32;
            for source in VERTICES {
                let t = ((source[0] as f64 - min.x as f64) / size.x as f64) as f32;
                let mut lift = source[1] - min.y;
                if TOP_ALIGNED {
                    lift -= size.y;
                }
                let across = ((source[2] as f64 - min.z as f64) / size.z as f64) as f32;
                let d = (along as f64 + across as f64 * step as f64) as f32;

                let point = sample(path, list.spline, d);
                let tangent = path.get_tangent(d, slerp);
                let forward = tangent.xz3d().normalized();
                let side = quat::rot90().rotate(forward);
                let up = tangent.cross(side);
                let radius =
                    get_radius(d, length, base_radius, list.random_scale, SCALE_WIDTH_WITH_LENGTH, noise);
                let mut left = point - side * radius;
                let mut right = point + side * radius;
                if SNAP_TO_TERRAIN {
                    left.y = height.get_height(left);
                    right.y = height.get_height(right);
                }
                left = left + up * list.mesh_offset;
                right = right + up * list.mesh_offset;

                let mut vertex = left.lerp(right, t);
                if (snap_start && d < 0.1) || (snap_end && d > length - 0.1) {
                    vertex.y = height.get_height(vertex);
                } else {
                    vertex.y += lift;
                }
                vertex = vertex - origin;
                if ROUND_VERTICES > 0 {
                    vertex.x = round(vertex.x, ROUND_VERTICES);
                    vertex.y = round(vertex.y, ROUND_VERTICES);
                    vertex.z = round(vertex.z, ROUND_VERTICES);
                }
                local.push(vertex);
            }
            tris.extend(TRIANGLES.iter().map(|t| {
                [first + t[0] as u32, first + t[1] as u32, first + t[2] as u32]
            }));
        }
        mesh.push_chunk(origin, &local, tris);
        chunk += SEGMENTS_PER_CHUNK;
    }
}

fn sample(path: &crate::stagekit::path::PathInterpolator, spline: bool, distance: f32) -> Vec3 {
    if spline {
        path.get_point_cubic_hermite(distance)
    } else {
        path.get_point(distance)
    }
}

/// `(float)Math.Round((double)value, digits)` — .NET scales by a power of ten, rounds half to even
/// and scales back, which is not `(x * 1e4).round() / 1e4` (that rounds half away from zero).
fn round(value: f32, digits: i32) -> f32 {
    let power = 10f64.powi(digits);
    ((value as f64 * power).round_ties_even() / power) as f32
}

#[cfg(test)]
mod tests;
