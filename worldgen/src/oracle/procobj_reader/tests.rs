use super::*;
use crate::unity::physx::{actor_bounds, raycast, Collider};

/// Builds a record the way `probe/ProceduralObjectTrace.cs`'s `BinaryWriter` does, so the fixture
/// is the format rather than a restatement of the reader.
#[derive(Default)]
struct Writer(Vec<u8>);

impl Writer {
    fn i32(&mut self, v: i32) -> &mut Self {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    fn f32(&mut self, v: f32) -> &mut Self {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    fn u8(&mut self, v: u8) -> &mut Self {
        self.0.push(v);
        self
    }
    fn xyz(&mut self, x: f32, y: f32, z: f32) -> &mut Self {
        self.f32(x).f32(y).f32(z)
    }
    /// Row-major identity, as the probe's `Matrix` writer emits it.
    fn identity(&mut self) -> &mut Self {
        for row in 0..4 {
            for col in 0..4 {
                self.f32(if row == col { 1.0 } else { 0.0 });
            }
        }
        self
    }
    fn name(&mut self, s: &str) -> &mut Self {
        self.i32(s.len() as i32);
        self.0.extend_from_slice(s.as_bytes());
        self
    }
}

/// One mesh object: a single triangle, so the counts are checkable by eye.
fn one_object() -> Vec<u8> {
    let mut w = Writer::default();
    w.i32(0);
    w.name("Road Mesh");
    w.i32(0); // mesh collider
    w.xyz(10.0, 0.0, -20.0); // position
    w.f32(0.0).f32(0.0).f32(0.0).f32(1.0); // rotation
    w.xyz(1.0, 1.0, 1.0); // lossyScale
    w.identity(); // localToWorld
    w.identity(); // worldToLocal
    w.xyz(-1.0, -2.0, -3.0); // bounds min
    w.xyz(1.0, 2.0, 3.0); // bounds max
    w.i32(3).i32(3); // 3 vertices, 3 indices
    w.xyz(0.0, 0.0, 0.0).xyz(1.0, 0.0, 0.0).xyz(0.0, 0.0, 1.0);
    w.i32(0).i32(1).i32(2);
    w.0
}

#[test]
fn reads_a_mesh_record() {
    let objects = read_objects(&one_object()).unwrap();
    assert_eq!(objects.len(), 1);
    let o = &objects[0];
    assert_eq!(o.name, "Road Mesh");
    assert_eq!(o.collider, Collider::Mesh);
    assert_eq!(o.vertices.len(), 3);
    assert_eq!(o.indices, vec![0, 1, 2]);
    assert_eq!(o.bounds.0, v3(-1.0, -2.0, -3.0));
    assert_eq!(o.position, v3(10.0, 0.0, -20.0));
}

#[test]
fn reads_two_records_back_to_back() {
    let mut bytes = one_object();
    bytes.extend(one_object());
    assert_eq!(read_objects(&bytes).unwrap().len(), 2);
}

/// A miss is not a zero height: `Apply` skips the cell entirely, so the two must not collapse.
#[test]
fn a_miss_is_distinct_from_a_zero_hit() {
    let mut w = Writer::default();
    w.i32(0).i32(0).i32(1).i32(0).i32(0); // index, x 0..1, z 0..0 — two cells
    w.u8(1).f32(0.0); // hit, at exactly zero
    w.u8(0).f32(0.0); // miss
    let hits = read_hits(&w.0).unwrap();
    assert_eq!(hits[0].cells, vec![Some(0.0), None]);
    assert_eq!(hits[0].expected_cells(), 2);
}

/// The rectangle is inclusive on both ends, as Apply's `for (i = z0; i <= z1; i++)` is. Off by one
/// here and every cell after the first row is read from the wrong offset.
#[test]
fn the_cell_rectangle_is_inclusive() {
    let mut w = Writer::default();
    w.i32(7).i32(2).i32(4).i32(10).i32(11); // x 2..4, z 10..11 — 3 * 2 = 6 cells
    for i in 0..6 {
        w.u8(1).f32(i as f32);
    }
    let hits = read_hits(&w.0).unwrap();
    assert_eq!(hits[0].expected_cells(), 6);
    assert_eq!(hits[0].cells.len(), 6);
    assert_eq!(hits[0].cells[5], Some(5.0));
}

#[test]
fn a_truncated_file_is_an_error_not_a_short_read() {
    let bytes = one_object();
    let err = read_objects(&bytes[..bytes.len() - 6]).unwrap_err();
    assert!(err.contains("wanted"), "{err}");
}

/// The counts come off the same stream as the data, so a misaligned read shows up as an absurd
/// count rather than as silence. Catch it there rather than allocating on it.
#[test]
fn a_misaligned_stream_is_rejected() {
    let mut w = Writer::default();
    w.i32(0);
    w.name("x");
    w.i32(0);
    w.xyz(0.0, 0.0, 0.0);
    w.f32(0.0).f32(0.0).f32(0.0).f32(1.0);
    w.xyz(1.0, 1.0, 1.0);
    w.identity();
    w.identity();
    w.xyz(0.0, 0.0, 0.0).xyz(0.0, 0.0, 0.0);
    w.i32(-1).i32(0);
    assert!(read_objects(&w.0).unwrap_err().contains("negative counts"));
}

/// An index past the vertex array would panic a raycaster later, a long way from the cause.
#[test]
fn an_out_of_range_index_is_rejected() {
    let mut bytes = one_object();
    let last = bytes.len() - 4;
    bytes[last..].copy_from_slice(&9i32.to_le_bytes());
    assert!(read_objects(&bytes).unwrap_err().contains("past 3 vertices"));
}

/// A 45-degree yaw about Y, row-major as the probe writes it.
fn yaw45() -> [[f32; 4]; 4] {
    let c = std::f32::consts::FRAC_1_SQRT_2;
    [[c, 0.0, c, 0.0], [0.0, 1.0, 0.0, 0.0], [-c, 0.0, c, 0.0], [0.0, 0.0, 0.0, 1.0]]
}

/// The rule, and the control that separates it from the wrong one.
///
/// A box yawed 45 degrees swings out to sqrt(2) in x and z and cannot move in y — which is exactly
/// the shape the capture showed, and why the vertex spelling read exact in y and metres short in x
/// and z.
///
/// The two spellings agree for a mesh whose only vertices ARE its box corners, so the second half is
/// the discriminator: a mesh whose vertices reach ±0.1 inside a ±1 local box. Passing the tighter box
/// gives a strictly smaller answer, so the arguments this function is fed are what decide the result
/// and a test that fed it the wrong box would fail.
#[test]
fn actor_bounds_swings_the_local_box_not_the_vertices() {
    let (lo, hi) = actor_bounds(&yaw45(), v3(-1.0, -0.5, -1.0), v3(1.0, 0.5, 1.0));
    let root2 = std::f32::consts::SQRT_2;
    assert!((hi.x - root2).abs() < 1e-6, "{hi:?}");
    assert!((lo.x + root2).abs() < 1e-6, "{lo:?}");
    // A yaw cannot move the y extent, which is exactly why the vertex spelling looked right.
    assert!((hi.y - 0.5).abs() < 1e-6, "{hi:?}");

    // Control: bounding the vertices of a mesh that does not fill its local box gives a smaller
    // answer, so the two spellings are distinguishable and this test is not vacuous.
    let (tight_lo, tight_hi) = actor_bounds(&yaw45(), v3(-0.1, -0.5, -0.1), v3(0.1, 0.5, 0.1));
    assert!(tight_hi.x < hi.x && tight_lo.x > lo.x, "{tight_lo:?} {tight_hi:?}");
}

/// The rule against the game's own answers, for every object the corpus records.
///
/// The count is asserted so an empty capture cannot masquerade as a pass — the trap COVERAGE §4
/// records for empty fixtures.
#[test]
#[cfg_attr(not(traces), ignore = "needs MAPX_TRACES")]
fn actor_bounds_matches_every_captured_collider() {
    let bytes = std::fs::read(crate::testkit::trace("25675327-1000-12345-procobj/procobj-meshes.bin")).unwrap();
    let objects = read_objects(&bytes).unwrap();

    let mut checked = 0;
    let mut worst = 0.0f32;
    for object in &objects {
        let Some((lo, hi)) = object.local_box() else { continue };
        let (min, max) = actor_bounds(&object.local_to_world, lo, hi);
        let gap = |a: Vec3, b: Vec3| (a.x - b.x).abs().max((a.y - b.y).abs()).max((a.z - b.z).abs());
        worst = worst.max(gap(min, object.bounds.0).max(gap(max, object.bounds.1)));
        checked += 1;
    }
    assert!(checked >= 20, "only {checked} objects carried a mesh");
    // 1.53e-5 m measured — one ulp at a 200 m coordinate, and only because `local_box` rebuilds the
    // local AABB from vertices where the game reads Unity's stored `m_LocalAABB`.
    assert!(worst < 1e-4, "worst bounds error {worst} m over {checked} objects");
}

/// PhysX's own bounds spelling against the same captured colliders, beside [`actor_bounds`].
#[test]
#[cfg_attr(not(traces), ignore = "needs MAPX_TRACES")]
fn physx_bounds_against_every_captured_collider() {
    let bytes = std::fs::read(crate::testkit::trace("25675327-1000-12345-procobj/procobj-meshes.bin")).unwrap();
    let objects = read_objects(&bytes).unwrap();
    let gap = |a: Vec3, b: Vec3| (a.x - b.x).abs().max((a.y - b.y).abs()).max((a.z - b.z).abs());
    let (mut exact_corner, mut exact_physx, mut exact_unity, mut checked) = (0, 0, 0, 0);
    for object in &objects {
        let Some((lo, hi)) = object.local_box() else { continue };
        let corner = actor_bounds(&object.local_to_world, lo, hi);
        let physx = raycast::physx_bounds(object.position, object.rotation, object.scale, lo, hi);
        let m = &object.local_to_world;
        let center = v3((lo.x + hi.x) * 0.5, (lo.y + hi.y) * 0.5, (lo.z + hi.z) * 0.5);
        let ext = v3((hi.x - lo.x) * 0.5, (hi.y - lo.y) * 0.5, (hi.z - lo.z) * 0.5);
        let c = raycast::multiply_point(m, center);
        let e = |r: usize| (m[r][0].abs() * ext.x + m[r][1].abs() * ext.y) + m[r][2].abs() * ext.z;
        let e = v3(e(0), e(1), e(2));
        let _ = (c, e);
        let (mn, mx) = physx;
        let c = v3((mn.x + mx.x) * 0.5, (mn.y + mx.y) * 0.5, (mn.z + mx.z) * 0.5);
        let e = v3((mx.x - mn.x) * 0.5, (mx.y - mn.y) * 0.5, (mx.z - mn.z) * 0.5);
        let unity = (v3(c.x - e.x, c.y - e.y, c.z - e.z), v3(c.x + e.x, c.y + e.y, c.z + e.z));
        let (ec, ep) = (gap(corner.0, object.bounds.0).max(gap(corner.1, object.bounds.1)),
                        gap(physx.0, object.bounds.0).max(gap(physx.1, object.bounds.1)));
        let eu = gap(unity.0, object.bounds.0).max(gap(unity.1, object.bounds.1));
        exact_unity += (eu == 0.0) as usize;
        println!("obj {} corner {ec:e} physx {ep:e} unity {eu:e}", object.index);
        exact_corner += (ec == 0.0) as usize;
        exact_physx += (ep == 0.0) as usize;
        checked += 1;
    }
    println!("exact: corner {exact_corner}/{checked} physx {exact_physx}/{checked} unity {exact_unity}/{checked}");
    assert!(checked >= 20);
}

#[test]
fn pairing_rejects_files_from_different_runs() {
    let objects = read_objects(&one_object()).unwrap();
    assert!(pair(objects, Vec::new()).unwrap_err().contains("different runs"));
}

/// One scale record: index, depth, then `depth` local scales nearest-first.
fn scale_chain(index: i32, chain: &[(f32, f32, f32)]) -> Vec<u8> {
    let mut w = Writer::default();
    w.i32(index).i32(chain.len() as i32);
    for &(x, y, z) in chain {
        w.xyz(x, y, z);
    }
    w.0
}

#[test]
fn scale_chain_multiplies_root_first() {
    let bytes = scale_chain(0, &[(0.9, 0.9, 0.9), (1.0, 1.0, 1.0), (2.0, 2.0, 2.0)]);
    let scales = read_scales(&bytes).unwrap();
    assert_eq!(scales[0].chain.len(), 3);
    let world = scales[0].world();
    assert_eq!(world.x, 2.0f32 * 1.0 * 0.9);
}

/// The capture that has no scale dump must score identically to one that ignores it, not error —
/// every older trace is that capture.
#[test]
fn an_absent_scale_dump_leaves_every_object_alone() {
    let mut objects = read_objects(&one_object()).unwrap();
    attach_scales(&mut objects, &[]).unwrap();
    assert!(objects[0].exact_scale.is_none());
}

/// A dump that covers only some objects would score part of the corpus on the exact scale and the
/// rest on the readback, then report one averaged percentage — the failure that looks like a result.
#[test]
fn a_partial_scale_dump_is_an_error_rather_than_a_silent_mix() {
    let mut objects = read_objects(&one_object()).unwrap();
    let scales = read_scales(&scale_chain(7, &[(1.0, 1.0, 1.0)])).unwrap();
    let err = attach_scales(&mut objects, &scales).unwrap_err();
    assert!(err.contains("not index 0"), "{err}");
}

#[test]
fn pairing_matches_on_index() {
    let objects = read_objects(&one_object()).unwrap();
    let mut w = Writer::default();
    w.i32(0).i32(0).i32(0).i32(0).i32(0);
    w.u8(1).f32(4.5);
    let hits = read_hits(&w.0).unwrap();
    let paired = pair(objects, hits).unwrap();
    assert_eq!(paired[0].0.index, paired[0].1.index);
    assert_eq!(paired[0].1.cells, vec![Some(4.5)]);
}
