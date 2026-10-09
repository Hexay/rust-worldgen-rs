use crate::formats::json;
use crate::prefab::terrainplacement;

fn placement(body: &str) -> Vec<terrainplacement::TerrainPlacement> {
    terrainplacement::read(json::parse(&format!("[{body}]")).unwrap().array()).unwrap()
}

const INERT: &str = r#"{"$type":"Monument","HeightMap":false,"AlphaMap":false,"WaterMap":false,
    "SplatMask":"0","BiomeMask":"0","TopologyMask":"0",
    "heightmap":{"guid":""},"splatmap0":{"guid":""},"splatmap1":{"guid":""},
    "alphamap":{"guid":""},"biomemap":{"guid":""},"topologymap":{"guid":""},
    "watermap":{"guid":""},"blendmap":{"guid":""}}"#;

/// `underwater_lab_{a,b,c,d}` carry one of these. Every `Should*` is false, so `Apply` writes
/// nothing and the order is portable from the modifiers alone, with no bake.
#[test]
fn an_inert_terrain_placement_writes_nothing() {
    assert!(placement(INERT)[0].writes().is_empty());
}

/// `fishing_village_{a,b,c}`'s placement: `TopologyMask` `-1` against a real `topologymap` guid.
#[test]
fn a_texture_backed_topology_placement_names_the_map_it_needs() {
    let body = INERT.replace(r#""TopologyMask":"0""#, r#""TopologyMask":"-1""#).replace(
        r#""topologymap":{"guid":""}"#,
        r#""topologymap":{"guid":"3c8c87e0e5a502d439a1cb9db828e756"}"#,
    );
    assert_eq!(placement(&body)[0].writes(), vec!["topologymap"]);
}

/// `ShouldSplat` needs *both* halves of the splat pair to resolve.
#[test]
fn a_splat_placement_needs_both_splat_textures() {
    let one = INERT
        .replace(r#""SplatMask":"0""#, r#""SplatMask":"Dirt, Sand""#)
        .replace(r#""splatmap0":{"guid":""}"#, r#""splatmap0":{"guid":"aa"}"#);
    assert!(placement(&one)[0].writes().is_empty());
    let both = one.replace(r#""splatmap1":{"guid":""}"#, r#""splatmap1":{"guid":"bb"}"#);
    assert_eq!(placement(&both)[0].writes(), vec!["splatmap"]);
}

/// The `mountain_*` shape: five maps at once, and the one place the `Mountain` subclass appears.
#[test]
fn a_mountain_placement_reads_as_the_mountain_subclass() {
    let body = INERT
        .replace(r#""$type":"Monument""#, r#""$type":"Mountain""#)
        .replace(r#""HeightMap":false"#, r#""HeightMap":true"#)
        .replace(r#""heightmap":{"guid":""}"#, r#""heightmap":{"guid":"0a20bb20"}"#);
    let read = placement(&body);
    assert_eq!(read[0].kind, terrainplacement::Kind::Mountain);
    assert_eq!(read[0].writes(), vec!["heightmap"]);
}
