use super::apply::apply;
use super::maps::Maps;
use super::*;
use crate::formats::json;
use crate::unity::quat::quat;
use crate::terrain::{Terrain, BIOME_CHANNELS, SPLAT_CHANNELS};
use super::bake::Textures;
use crate::formats::bake::placements::{Kind as MapKind, Map};

/// A uniform map of `texel`, in the storage the bake would have produced for `kind`.
fn uniform(kind: MapKind, side: i32, texel: &[u8]) -> Map {
    let data = texel.repeat((side * side) as usize);
    Map::new(side, side, kind, data)
}

fn placement(overrides: &[(&str, &str)]) -> TerrainPlacement {
    let mut body = String::from(
        r#""$type":"Monument","Radius":150.0,"Fade":40.0,
           "AutoCliffSplat":false,"AutoCliffTopology":false,"RemoveExistingTopology":false,
           "size":[128.0,32.0,128.0],"extents":[64.0,16.0,64.0],"offset":[0.0,0.0,0.0],
           "HeightMap":false,"AlphaMap":false,"WaterMap":false,
           "SplatMask":"0","BiomeMask":"0","TopologyMask":"0",
           "heightmap":{"guid":""},"splatmap0":{"guid":""},"splatmap1":{"guid":""},
           "alphamap":{"guid":""},"biomemap":{"guid":""},"topologymap":{"guid":""},
           "watermap":{"guid":""},"blendmap":{"guid":""},
           "worldPosition":[0.0,0.0,0.0],"worldRotation":[0.0,0.0,0.0,1.0]"#,
    );
    for (key, value) in overrides {
        let from = format!("\"{key}\":");
        let at = body.find(&from).expect("unknown key");
        let end = body[at..].find(',').map(|e| at + e).unwrap_or(body.len());
        body.replace_range(at..end, &format!("\"{key}\":{value}"));
    }
    let value = json::parse(&format!("[{{{body}}}]")).unwrap();
    read(value.array()).unwrap().pop().unwrap()
}

fn world() -> Terrain {
    Terrain::new(1000, crate::terrain::POSITION_Y)
}

fn maps(terrain: &Terrain) -> Maps<'_> {
    let side = terrain.splat_len();
    Maps::new(
        terrain,
        vec![0; terrain.height_len()],
        vec![0; side],
        vec![0; side * BIOME_CHANNELS],
        vec![0; side * SPLAT_CHANNELS],
        vec![0; side],
        &Default::default(),
        &Default::default(),
    )
    .unwrap()
}

/// `mountain_1`'s `TerrainPlacement` and the transform `traces/mountain-1337-5000` recorded for
/// the single monument order 11 placed, at seed 1337 / size 5000.
fn mountain_1() -> (TerrainPlacement, crate::unity::Vec3, crate::unity::quat::Quat, crate::unity::Vec3) {
    let value = json::parse(
        r#"[{"$type":"Mountain","Fade":10.0,"AutoCliffSplat":false,"AutoCliffTopology":true,
             "HeightMap":true,"AlphaMap":true,"WaterMap":false,
             "SplatMask":"138","BiomeMask":"Arctic","TopologyMask":"-1",
             "size":[1000.0,150.0,1000.0],"extents":[500.0,75.0,500.0],"offset":[0.0,0.0,0.0],
             "heightmap":{"guid":"0a20bb20e275848f787e6880ee1bed3d"},
             "splatmap0":{"guid":"a00b8802db57f4566be9ddbb2e96ae53"},
             "splatmap1":{"guid":"cf54bd3b34d8343bba8ef88512ec4bd1"},
             "alphamap":{"guid":"ba17a2c71803a4acdb08d05dc86e497b"},
             "biomemap":{"guid":"c7f4778bdb43843798c3516957d14aee"},
             "topologymap":{"guid":"69578915f348f478dad947e8416d2ee4"},
             "watermap":{"guid":""},"blendmap":{"guid":""},
             "worldPosition":[0.0,0.0,0.0],"worldRotation":[0.0,0.0,0.0,1.0]}]"#,
    )
    .unwrap();
    (
        read(value.array()).unwrap().pop().unwrap(),
        crate::unity::v3(1082.803, 23.41659, -1122.26587),
        quat(0.0, 0.9924442, 0.0, 0.122696944),
        crate::unity::v3(1.00000024, 1.0, 1.00000024),
    )
}

/// `Mountain.ApplyAlpha` and both subclasses' `ApplyWater` are empty, so a resolving `alphamap`
/// guid with `AlphaMap` true — which `mountain_1` has — must not be counted. `Apply` dispatches on
/// `ShouldAlpha()` alone and lands in an empty body; asking the bake for that texture would send it
/// after pixels nothing reads.
#[test]
fn mountain_does_not_need_the_alphamap_it_passes_shouldalpha_for() {
    let (placement, ..) = mountain_1();
    assert!(placement.alpha_map && !placement.guids.alphamap.is_empty());
    assert_eq!(placement.writes(), vec!["heightmap", "splatmap", "biomemap", "topologymap"]);
    assert_eq!(placement.required_guids().len(), 5, "the splat pair is two textures");
}

/// The one part of the stamp that is checkable without the texture bake.
///
/// Every cell `traces/mountain-1337-5000` shows changed across the order-11 boundary has to lie
/// inside the quad the port rasterises, because the corners come from `Matrix4x4::TRS` and
/// `MultiplyPoint3x4` and nothing else. The measured boxes below are from that trace's own
/// `011-PlaceMonuments-in` → `011-PlaceMonuments` diff: height 316,001 cells, topology 47,029,
/// biome 121,357, splat 186,564.
///
/// It is one-sided — a changed cell proves the quad reaches it, an unchanged one proves nothing —
/// so this can catch a wrong `TRS`, not bless a right one. The tightest edge is topology's `z`,
/// which stops one cell inside the quad.
#[test]
fn the_mountain_1_footprint_contains_every_cell_the_capture_changed() {
    let (placement, pos, rot, scale) = mountain_1();
    let terrain = Terrain::new(5000, crate::terrain::POSITION_Y);
    let frame = super::apply::Frame::new(&placement, pos, rot, scale, false);

    let height = super::apply::footprint(&frame, &terrain, terrain.height_res).unwrap();
    let side = super::apply::footprint(&frame, &terrain, terrain.splat_res).unwrap();
    assert_eq!(height, (2438, 3432, 631, 1626));
    assert_eq!(side, (1219, 1716, 315, 812));

    let inside = |quad: (i32, i32, i32, i32), seen: (i32, i32, i32, i32), what: &str| {
        assert!(
            quad.0 <= seen.0 && seen.1 <= quad.1 && quad.2 <= seen.2 && seen.3 <= quad.3,
            "{what}: the capture changed {seen:?}, outside the rasterised quad {quad:?}"
        );
    };
    inside(height, (2618, 3270, 768, 1482), "height");
    inside(side, (1222, 1674, 348, 811), "topology");
    inside(side, (1315, 1625, 391, 732), "biome");
    inside(side, (1309, 1631, 384, 740), "splat");
}

#[test]
fn an_unported_subclass_is_an_error() {
    let value = json::parse(r#"[{"$type":"Cliff"}]"#).unwrap();
    assert!(read(value.array()).unwrap_err().contains("Cliff"));
}

/// `Monument`'s `if (Radius == 0f) Radius = extents.x;`. `underwater_lab_*` relies on it: its
/// placement has `Radius` 0 and `extents` 0, so the footprint collapses.
#[test]
fn a_zero_radius_falls_back_to_the_x_extent() {
    assert_eq!(placement(&[("Radius", "0.0")]).resolved_radius(), 64.0);
    assert_eq!(placement(&[]).resolved_radius(), 150.0);
}

/// The `underwater_lab_{a,b,c,d}` case: no texture resolves and no mask is set, so `Apply` writes nothing at all.
#[test]
fn an_inert_placement_writes_nothing() {
    let terrain = world();
    let mut maps = maps(&terrain);
    let before = maps.topology.clone();
    apply(
        &placement(&[]),
        &Textures::default(),
        &mut maps,
        crate::unity::v3(0.0, 0.0, 0.0),
        quat(0.0, 0.0, 0.0, 1.0),
        crate::unity::v3(1.0, 1.0, 1.0),
    )
    .unwrap();
    assert_eq!(maps.topology, before);
    assert!(maps.height.iter().all(|&h| h == 0));
}

/// A guid the bake cannot resolve is a bake gap, not an absent map: silently skipping it would
/// under-write the terrain and the layer diff would blame something else.
#[test]
fn an_unresolvable_guid_is_an_error_naming_the_slot() {
    let terrain = world();
    let mut maps = maps(&terrain);
    let error = apply(
        &placement(&[("topologymap", r#"{"guid":"deadbeef"}"#), ("TopologyMask", "\"-1\"")]),
        &Textures::default(),
        &mut maps,
        crate::unity::v3(0.0, 0.0, 0.0),
        quat(0.0, 0.0, 0.0, 1.0),
        crate::unity::v3(1.0, 1.0, 1.0),
    )
    .unwrap_err();
    assert!(error.contains("topologymap") && error.contains("deadbeef"), "{error}");
}

/// `Monument.ApplyTopology` has no radial test, so a uniform texture paints by footprint alone: only
/// the `extents` box of the `±Radius` quad (the clamped edge texel outside it is never read).
/// Designed: `Radius` 150 over `extents` 64, yawed 30 degrees so the box is not cell-aligned.
#[test]
fn a_topology_stamp_paints_only_the_extents_box() {
    let terrain = world();
    let res = terrain.splat_res;
    let placement = placement(&[("topologymap", r#"{"guid":"topo"}"#), ("TopologyMask", "\"-1\"")]);
    let mut bake = Textures::default();
    bake.insert("topo", uniform(MapKind::Int, 8, &(1i32 << 10).to_le_bytes()));
    let (pos, rot, scale) = (
        crate::unity::v3(37.5, 0.0, -81.25),
        quat(0.0, 0.258819, 0.0, 0.9659258),
        crate::unity::v3(1.0, 1.0, 1.0),
    );
    let mut maps = maps(&terrain);
    apply(&placement, &bake, &mut maps, pos, rot, scale).unwrap();
    let painted_map = maps.topology;
    let frame = super::apply::Frame::new(&placement, pos, rot, scale, false);
    let quad = super::apply::collect(&terrain, res, frame.corners(frame.radius, frame.radius));
    let painted = |(x, z): (i32, i32)| painted_map[(z * res + x) as usize] == 1 << 10;

    let mut inside = 0;
    for &(x, z) in &quad {
        let want = super::monument::inside(frame.local(&terrain, res, x, z), placement.extents);
        assert_eq!(painted((x, z)), want, "cell ({x}, {z})");
        inside += want as usize;
    }
    assert_eq!(painted_map.iter().filter(|&&t| t != 0).count(), inside);
    assert!(inside * 4 < quad.len(), "{inside} of {} quad cells: the extents test did nothing", quad.len());
    // Area check independent of the predicate: 128 m squared over (1000/512 m) cells is ~4295.
    let expected = 128.0 * 128.0 / (1000.0f64 / res as f64).powi(2);
    assert!((inside as f64 - expected).abs() < expected * 0.03, "{inside} cells vs ~{expected:.0}");
}

/// The mask is applied to the sampled word, not merely used as a gate: a bit the texture carries
/// but the mask does not must not reach the map.
#[test]
fn the_topology_mask_filters_the_sampled_word() {
    let terrain = world();
    let mut maps = maps(&terrain);
    let mut bake = Textures::default();
    bake.insert("topo", uniform(MapKind::Int, 8, &((1i32 << 10) | (1 << 21)).to_le_bytes()));
    apply(
        &placement(&[("topologymap", r#"{"guid":"topo"}"#), ("TopologyMask", "\"Monument\"")]),
        &bake,
        &mut maps,
        crate::unity::v3(0.0, 0.0, 0.0),
        quat(0.0, 0.0, 0.0, 1.0),
        crate::unity::v3(1.0, 1.0, 1.0),
    )
    .unwrap();
    assert!(maps.topology.contains(&(1 << 10)));
    assert!(maps.topology.iter().all(|&t| t & (1 << 21) == 0), "Building leaked past the mask");
}

/// `Monument.HeightBlendOverlapsTopology` without a blend map: the cells are the radial disc
/// (`Radius` 150, any weight > 0), so River inside it rejects and River in the square's corner,
/// outside the disc, does not.
#[test]
fn height_blend_rejects_river_inside_the_radial_blend_only() {
    use super::blend::BlendCells;
    let placement = placement(&[("HeightMap", "true"), ("heightmap", r#"{"guid":"h"}"#)]);
    let cells = BlendCells::new(&placement, None).expect("a height-writing Monument has cells");
    let terrain = world();
    let res = terrain.splat_res;
    let river_at = |x: f32, z: f32| {
        let mut topology = vec![0i32; terrain.splat_len()];
        let nx = crate::terrain::sample::normalize_x(&terrain, x);
        let nz = crate::terrain::sample::normalize_z(&terrain, z);
        let (cx, cz) = ((nx * res as f32) as i32, (nz * res as f32) as i32);
        topology[(cz * res + cx) as usize] = 16384;
        topology
    };
    let origin = crate::unity::v3(0.0, 0.0, 0.0);
    let (rot, scale) = (quat(0.0, 0.0, 0.0, 1.0), crate::unity::v3(1.0, 1.0, 1.0));
    let overlaps = |topology: &[i32], mask: i32| cells.overlaps(&terrain, topology, origin, rot, scale, mask);
    assert!(overlaps(&river_at(100.0, 0.0), 16384));
    assert!(!overlaps(&river_at(100.0, 0.0), 128), "the mask selects the topology");
    assert!(!overlaps(&river_at(230.0, 0.0), 16384));
    assert!(!overlaps(&river_at(140.0, 140.0), 16384), "the square's corner is outside the blend disc");
}

#[test]
fn height_blend_has_no_cells_without_shouldheight() {
    assert!(super::blend::BlendCells::new(&placement(&[]), None).is_none());
}
