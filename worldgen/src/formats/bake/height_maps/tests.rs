use super::*;

/// A library with one prefab, two objects and one shared mesh — the artefact's shape, written out
/// rather than round-tripped, so the fixture is the format and not a restatement of the reader.
///
/// **The mesh id is a real one, and that is load-bearing.** `-8329494666756494802` does not survive
/// a round trip through `f64`; a made-up small id would have let the number spelling pass here and
/// fail on every real prefab.
fn fixture() -> String {
    r#"{
  "meshes": {
    "-8329494666756494802": {"aabb":{"center":[0.0,1.0,0.0],"extent":[2.0,0.5,3.0]},
      "vertices":[[0.0,0.0,0.0],[1.0,0.0,0.0],[0.0,0.0,1.0]],"indices":[0,1,2]}
  },
  "prefabs": [
    {"name": "assets/Bundled/Prefabs/Autospawn/Monument/Harbor/harbor_1.prefab",
     "objects": [
       {"name":"Add_To_Height","local":[1.0,0.0,0.0,0.0, 0.0,1.0,0.0,0.0, 0.0,0.0,1.0,0.0, 5.0,6.0,7.0,1.0],
        "position":[5.0,6.0,7.0],"rotation":[0.0,0.7071068,0.0,0.7071068],"scale":[0.5,2.0,0.25],
        "collider":{"kind":"MeshCollider","mesh":"-8329494666756494802","resolved":true}},
       {"name":"Add_To_Height_Box","local":[1.0,0.0,0.0,0.0, 0.0,1.0,0.0,0.0, 0.0,0.0,1.0,0.0, 0.0,0.0,0.0,1.0],
        "collider":{"kind":"BoxCollider","center":[0.0,0.0,0.0],"size":[4.0,2.0,6.0]}}
     ]}
  ]
}"#
    .to_string()
}

/// `Library` is deliberately not `Debug` — it carries every mesh's vertex buffer, and a failing
/// assertion that printed one would bury the message. So the error is surfaced directly.
/// A fresh path per call, and it has to be.
///
/// Keying on the content — or on its length — makes the three tests that share a fixture write the
/// SAME file concurrently, and one reads it half-written: "unexpected end of input", which reads as
/// a parser bug rather than a test-harness one. Tests run in parallel, so uniqueness per call is the
/// only safe key.
fn read(text: &str) -> Result<Library, String> {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let at = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("heightmaplib-{}-{at}.json", std::process::id()));
    std::fs::write(&path, text).unwrap();
    let library = Library::read(&path);
    let _ = std::fs::remove_file(&path);
    library
}

fn error(text: &str) -> String {
    match read(text) {
        Ok(_) => panic!("expected a refusal, got a library"),
        Err(message) => message,
    }
}

#[test]
fn reads_a_prefab_and_shares_the_mesh_table() {
    let lib = read(&fixture()).unwrap();
    assert_eq!(lib.prefabs(), 1);
    assert_eq!(lib.total(), 2);
    assert_eq!(lib.meshes.len(), 1);

    // The key is the asset path, matched case-insensitively against `assetrules`' lowercased one.
    let objects = lib.objects("ASSETS/BUNDLED/PREFABS/AUTOSPAWN/MONUMENT/HARBOR/HARBOR_1.PREFAB");
    assert_eq!(objects.len(), 2);
    assert!(lib.objects("assets/nothing.prefab").is_empty());
}

/// The artefact is column-major and `Matrix4x4` is row-major, so the translation has to come out of
/// the last COLUMN. Read straight through it lands in the last row and every composed position is
/// wrong by the rotation — the fault `stagekit::dungeon::bake::matrix` documents.
#[test]
fn the_local_matrix_is_transposed_out_of_column_major() {
    let lib = read(&fixture()).unwrap();
    let m = &lib.objects("assets/bundled/prefabs/autospawn/monument/harbor/harbor_1.prefab")[0].local;
    assert_eq!((m.m[0][3], m.m[1][3], m.m[2][3]), (5.0, 6.0, 7.0));
    assert_eq!((m.m[3][0], m.m[3][1], m.m[3][2]), (0.0, 0.0, 0.0));
}

/// The pose is read as `[x, y, z, w]` and a missing one is the IDENTITY, not zeros.
///
/// Both halves matter. A quaternion read in the wrong order is a rotation about the wrong axis that
/// still normalises and still raycasts, so it produces a plausible wrong height rather than an error
/// — the second object here has no `rotation` field at all, which is what a bake predating them
/// writes, and a zero quaternion there would collapse every hit to the origin.
#[test]
fn the_pose_is_xyzw_and_absent_means_identity() {
    let lib = read(&fixture()).unwrap();
    let objects = lib.objects("assets/bundled/prefabs/autospawn/monument/harbor/harbor_1.prefab");

    let q = objects[0].rotation;
    assert_eq!((q.x, q.z), (0.0, 0.0));
    let s = std::f32::consts::FRAC_1_SQRT_2;
    assert!((q.y - s).abs() < 1e-6 && (q.w - s).abs() < 1e-6, "{q:?}");
    assert_eq!((objects[0].scale.x, objects[0].scale.y, objects[0].scale.z), (0.5, 2.0, 0.25));
    assert_eq!(objects[0].position, v3(5.0, 6.0, 7.0), "and it is not the matrix's column");

    let q = objects[1].rotation;
    assert_eq!((q.x, q.y, q.z, q.w), (0.0, 0.0, 0.0, 1.0), "an absent rotation is the identity");
    assert_eq!((objects[1].scale.x, objects[1].scale.y, objects[1].scale.z), (1.0, 1.0, 1.0));
}

/// A `BoxCollider`'s `m_Size` is a FULL size and a mesh's `m_Extent` is a HALF one. Treating them
/// alike is a factor-of-two error on the cell rectangle that reads as a scale bug.
#[test]
fn a_box_size_halves_and_a_mesh_extent_does_not() {
    let lib = read(&fixture()).unwrap();
    let objects = lib.objects("assets/bundled/prefabs/autospawn/monument/harbor/harbor_1.prefab");

    let (lo, hi) = lib.local_box(&objects[1].collider);
    assert_eq!((lo.x, hi.x), (-2.0, 2.0), "a 4-wide box spans -2..2");
    assert_eq!((lo.z, hi.z), (-3.0, 3.0));

    let (lo, hi) = lib.local_box(&objects[0].collider);
    assert_eq!((lo.y, hi.y), (0.5, 1.5), "centre 1 extent 0.5 spans 0.5..1.5");
}

/// A mesh reference the table cannot answer is refused, not skipped. A dropped object is a height
/// residual with nothing pointing at its cause, which is the harder fault to read.
#[test]
fn an_unresolved_mesh_is_an_error() {
    let text = fixture().replace("\"mesh\":\"-8329494666756494802\"", "\"mesh\":\"1234\"");
    let err = error(&text);
    assert!(err.contains("1234"), "{err}");
}

#[test]
fn an_index_past_the_vertices_is_rejected() {
    let text = fixture().replace("\"indices\":[0,1,2]", "\"indices\":[0,1,9]");
    assert!(error(&text).contains("past 3"));
}

#[test]
#[cfg_attr(not(bakes), ignore = "needs the bakes")]
fn the_baked_library_carries_every_object() {
    let lib = Library::read(&crate::testkit::input("MAPX_HEIGHT_MAPS")).unwrap();
    assert!(lib.prefabs() >= 100, "only {} prefabs", lib.prefabs());
    assert!(lib.total() >= 900, "only {} objects", lib.total());
    assert!(!lib.meshes.is_empty());
    for mesh in &lib.meshes {
        assert!(!mesh.vertices.is_empty(), "a table mesh carries no geometry");
    }

    // The bake counts 969 objects across 180 prefabs, 26 of them with a null `m_Mesh`. Asserting
    // the split rather than only the total, because `Collider::Empty` is the branch that could
    // silently swallow a real collider — a drop there would read as a smaller residual, not an error.
    let mut empty = 0;
    for objects in lib.objects.values() {
        for object in objects {
            if matches!(object.collider, Collider::Empty) {
                empty += 1;
            }
        }
    }
    assert!(empty < lib.total() / 4, "{empty} of {} objects have no mesh", lib.total());
}
