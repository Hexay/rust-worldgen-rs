use super::*;

fn read(text: &str) -> Result<Library, String> {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let at = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("pathmeshlib-{}-{at}.json", std::process::id()));
    std::fs::write(&path, text).unwrap();
    let library = Library::read(&path);
    let _ = std::fs::remove_file(&path);
    library
}

/// Two scenes carrying the same class, which is the artefact's real shape: `maps.bundle` holds 25
/// mesh-stage components across sixteen scenes and several have an EMPTY array.
fn fixture() -> String {
    r#"{
  "stages": [
    {"scene":"BuildPlayer-MonumentIsland_Bradley","class":"GenerateRoadMeshes","fields":{
      "RoadMeshes":[{"name":"decoy","centre":[0.0,0.0,0.0],"extent":[1.0,1.0,1.0],
        "positions":[[0.0,0.0,0.0],[1.0,0.0,0.0],[0.0,0.0,1.0]],"indices":[0,1,2]}]}},
    {"scene":"BuildPlayer-Procedural Map","class":"GenerateRoadMeshes","fields":{
      "RoadMeshes":[
        {"name":"road_LOD0","centre":[0.0,0.1,9.0],"extent":[4.5,0.1,9.0],
         "positions":[[-4.5,0.0,0.0],[4.5,0.0,0.0],[0.0,0.0,18.0]],"indices":[0,1,2]},
        {"name":"road_LOD2","centre":[0.0,0.2,9.0],"extent":[4.0,0.2,9.0],
         "positions":[[-4.0,0.0,0.0],[4.0,0.0,0.0]],"indices":[]}
      ]}}
  ]
}"#
    .to_string()
}

/// The scene filter is the point of the key. `MonumentIsland_Bradley` carries a `GenerateRoadMeshes`
/// too, and several such components ship an empty array — picking one of those generates no road
/// mesh at all while every read reports success.
#[test]
fn only_the_procedural_map_scene_is_read() {
    let lib = read(&fixture()).unwrap();
    let templates = lib.templates("GenerateRoadMeshes", "RoadMeshes");
    assert_eq!(templates.len(), 2);
    assert_eq!(templates[0].name, "road_LOD0");
    assert!(lib.templates("GenerateRoadMeshes", "RailMeshes").is_empty());
}

/// `min`/`size` come from the LAST template, not the collider's. Here the two differ in x, so a
/// reader that took mesh 0's box would put every vertex at a different `t` across the road.
#[test]
fn the_bounds_come_from_the_last_template() {
    let lib = read(&fixture()).unwrap();
    let templates = lib.templates("GenerateRoadMeshes", "RoadMeshes");
    let (min, size) = templates[templates.len() - 1].min_size();
    assert_eq!((min.x, size.x), (-4.0, 8.0), "LOD2 spans 8, LOD0 spans 9");

    let (min0, size0) = templates[0].min_size();
    assert_eq!((min0.x, size0.x), (-4.5, 9.0), "and they really do differ");
}

/// Built directly rather than by patching [`fixture`]: a `replace` that silently matches nothing
/// leaves a valid document and the test passes without exercising anything.
#[test]
fn an_index_past_the_vertices_is_rejected() {
    let bad = r#"{"stages":[{"scene":"BuildPlayer-Procedural Map","class":"GenerateRoadMeshes",
      "fields":{"RoadMeshes":[{"name":"bad","centre":[0.0,0.0,0.0],"extent":[1.0,1.0,1.0],
        "positions":[[0.0,0.0,0.0],[1.0,0.0,0.0],[0.0,0.0,1.0]],"indices":[0,1,9]}]}}]}"#;
    let err = match read(bad) {
        Ok(_) => panic!("expected a refusal"),
        Err(message) => message,
    };
    assert!(err.contains("past 3"), "{err}");
}

#[test]
fn a_partial_triangle_is_rejected() {
    let bad = r#"{"stages":[{"scene":"BuildPlayer-Procedural Map","class":"GenerateRoadMeshes",
      "fields":{"RoadMeshes":[{"name":"bad","centre":[0.0,0.0,0.0],"extent":[1.0,1.0,1.0],
        "positions":[[0.0,0.0,0.0],[1.0,0.0,0.0],[0.0,0.0,1.0]],"indices":[0,1]}]}}]}"#;
    let err = match read(bad) {
        Ok(_) => panic!("expected a refusal"),
        Err(message) => message,
    };
    assert!(err.contains("whole triangles"), "{err}");
}

#[test]
#[cfg_attr(not(bakes), ignore = "needs the bakes")]
fn the_baked_templates_carry_the_road_mesh() {
    let lib = Library::read(&crate::testkit::input("MAPX_PATH_MESHES")).unwrap();
    let templates = lib.templates("GenerateRoadMeshes", "RoadMeshes");
    assert_eq!(templates.len(), 3, "RoadMeshes is three LODs");
    assert!(!templates[0].vertices.is_empty());
    assert_eq!(templates[0].indices.len() % 3, 0);

    // `road_9x18_asphalt` — the asset name states its own box, so this is a real cross-check on the
    // decode rather than a restatement of it.
    let (_, size) = templates[templates.len() - 1].min_size();
    assert!((size.x - 9.0).abs() < 0.01, "width {} is not 9", size.x);
    assert!((size.z - 18.0).abs() < 0.01, "length {} is not 18", size.z);
}
