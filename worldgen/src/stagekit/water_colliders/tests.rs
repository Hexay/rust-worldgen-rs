use super::*;

/// The decode is only trustworthy if the vertices reproduce `m_LocalAABB`, which Unity wrote from
/// the same array at import time. This is the same check `rustmap-assets`' `meshcheck` bin makes,
/// restated here so a future edit to the table cannot silently move the sheet.
#[test]
fn the_vertex_table_reproduces_the_authored_bounding_box() {
    let axis = |i: usize| {
        let lo = VERTICES.iter().map(|v| v[i]).fold(f32::MAX, f32::min);
        let hi = VERTICES.iter().map(|v| v[i]).fold(f32::MIN, f32::max);
        (lo, hi)
    };
    for i in 0..3 {
        let (lo, hi) = axis(i);
        assert!((lo - (AABB_CENTRE[i] - AABB_EXTENT[i])).abs() < 2e-6, "axis {i} min");
        assert!((hi - (AABB_CENTRE[i] + AABB_EXTENT[i])).abs() < 2e-6, "axis {i} max");
    }
}

/// Every triangle indexes the table, and the sheet is closed enough that its 24 faces cover the
/// 4x5 grid exactly once — 24 = 2 * 3 * 4 quads.
#[test]
fn the_triangles_index_the_vertex_table() {
    assert_eq!(TRIANGLES.len(), 24);
    for t in TRIANGLES {
        for i in t {
            assert!((i as usize) < VERTICES.len());
        }
    }
}

/// `Math.Round(double, int)` rounds half to even, so 0.00005 goes down and 0.00015 goes up.
/// `(x * 1e4).round() / 1e4` rounds both away from zero and is off by a step on the first.
#[test]
fn rounding_is_half_to_even() {
    assert_eq!(round(0.00005, 4), 0.0);
    assert_eq!(round(0.00015, 4), 0.0002);
    assert_eq!(round(-0.00005, 4), 0.0);
    assert_eq!(round(1.23456, 4), 1.2346);
}

/// One chunk at the world origin: local and world vertices coincide.
fn colliders<const N: usize>(terrain: &Terrain, verts: &[Vec3], tris: [[u32; 3]; N]) -> WaterColliders {
    let mut mesh = Mesh::default();
    mesh.push_chunk(v3(0.0, 0.0, 0.0), verts, tris);
    WaterColliders::index(terrain, mesh)
}

/// The ray is moved into the chunk's frame and the hit moved back out by `p.y`. Designed so every
/// step is exact (det 256, u = v = 0.25): the answer is `0.3f + 25.35f`, rounded once. A face whose
/// winding points down is still hit.
#[test]
fn the_hit_is_rebuilt_in_the_chunk_frame() {
    let terrain = Terrain::new(1000, -500.0);
    let local = [v3(-8.0, 0.3, -8.0), v3(-8.0, 0.3, 8.0), v3(8.0, 0.3, -8.0)];
    for tris in [[0, 1, 2], [0, 2, 1]] {
        let mut mesh = Mesh::default();
        mesh.push_chunk(v3(100.0, 25.35, 100.0), &local, [tris]);
        let colliders = WaterColliders::index(&terrain, mesh);
        assert_eq!(colliders.raycast(v3(96.0, 0.0, 96.0)), 0.3f32 + 25.35f32, "{tris:?}");
    }
}

/// A ray over the middle of one horizontal triangle reads its interpolated height, and a ray
/// outside every triangle falls through to the ocean level.
#[test]
fn a_ray_reads_the_triangle_it_lands_on() {
    let verts =
        vec![v3(0.0, 10.0, 0.0), v3(10.0, 10.0, 0.0), v3(0.0, 20.0, 10.0), v3(10.0, 20.0, 10.0)];
    let terrain = Terrain::new(1000, -500.0);
    let colliders = colliders(&terrain, &verts, [[0, 1, 2], [1, 3, 2]]);
    assert!((colliders.raycast(v3(2.0, 0.0, 5.0)) - 15.0).abs() < 1e-4);
    assert_eq!(colliders.raycast(v3(2.0, 0.0, -5.0)), OCEAN_LEVEL);
}

/// Two stacked sheets: the raycast is the *nearest* hit to a ray coming from `TerrainMeta.Max.y`,
/// which is the highest surface, not the first triangle in the list.
#[test]
fn a_ray_takes_the_highest_of_two_surfaces() {
    let verts = vec![
        v3(0.0, 5.0, 0.0),
        v3(10.0, 5.0, 0.0),
        v3(0.0, 5.0, 10.0),
        v3(0.0, 30.0, 0.0),
        v3(10.0, 30.0, 0.0),
        v3(0.0, 30.0, 10.0),
    ];
    let terrain = Terrain::new(1000, -500.0);
    let colliders = colliders(&terrain, &verts, [[0, 1, 2], [3, 4, 5]]);
    assert!((colliders.raycast(v3(1.0, 0.0, 1.0)) - 30.0).abs() < 1e-4);
}
