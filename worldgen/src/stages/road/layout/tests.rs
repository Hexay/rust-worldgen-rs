use super::costmap::map_index;
use crate::terrain::sample::denormalize_x;
use crate::terrain::sample::coordinate;

/// The dumped `ProcgenStartNode` chain is the only input this stage cannot derive, so it gets a
/// second, independent witness: re-running the ported `GenerateRoadRing` from its own boundary
/// must produce the same every-eighth anchor set the probe recorded. Opt-in via
/// `cargo test -- --ignored` — it re-runs a 600x600 A* ring over the 4500 trace.
#[test]
#[ignore = "slow: a 600x600 A* ring at size 4500; needs MAPX_TRACES"]
fn the_dumped_ring_chain_matches_a_re_run_of_the_ring_stage() {
    use crate::stagekit::path::dump::Procgen;
    use crate::stages::powerline_layout::road_ring;
    use crate::terrain::{Terrain, POSITION_Y};

    let trace = crate::testkit::port_trace("4500-1337");
    let dumped = crate::stagekit::path::dump::read(&crate::testkit::stage(&trace, "GenerateRoadRing"), "Road")
        .expect("the ring's -out snapshot");
    let [ring] = &dumped[..] else { panic!("expected one road at the ring boundary") };
    let Procgen::Nodes(nodes) = &ring.procgen else { panic!("the ring dump carries no chain") };

    let anchors: Vec<[i32; 2]> =
        nodes.iter().enumerate().filter(|(i, _)| (i + 1) % 8 == 0).map(|(_, n)| *n).collect();

    let terrain = Terrain::new(4500, POSITION_Y);
    let res = (4500f32 / 7.5) as i32;
    let rerun = road_ring::seed_points(&trace, &terrain, res).expect("re-running GenerateRoadRing");
    let rerun: Vec<[i32; 2]> = rerun.iter().map(|p| [p.x, p.y]).collect();

    assert_eq!(rerun.len(), anchors.len(), "anchor counts differ");
    assert_eq!(rerun, anchors);
}

/// `TerrainMap.Index` truncates and clamps against `res`, not `res - 1`, so the top edge is only
/// kept in range by the clamp.
#[test]
fn map_index_clamps_rather_than_scaling_by_res_minus_one() {
    assert_eq!(map_index(1.0, 512), 511);
    assert_eq!(map_index(-0.1, 512), 0);
    assert_eq!(map_index(0.5, 512), 256);
}

#[test]
fn the_cell_centre_round_trips_through_map_index() {
    assert_eq!(coordinate(0, 512), 0.5 / 512.0);
    assert_eq!(coordinate(511, 512), 511.5 / 512.0);
    for x in [0, 1, 255, 511] {
        assert_eq!(map_index(coordinate(x, 512), 512), x);
    }
}

/// `DenormalizeX` narrows **once**, at the return; the f32 spelling `pos + n * size` lands an ulp
/// off. Pins an input where the two spellings disagree.
#[test]
fn denormalize_narrows_once_and_not_at_the_product() {
    use crate::terrain::{Terrain, POSITION_Y};

    let terrain = Terrain::new(4500, POSITION_Y);
    let norm_x = f32::from_bits(0x3e57_976f);
    let narrow = terrain.position.x + norm_x * terrain.extent.x;
    assert_eq!(denormalize_x(&terrain, norm_x).to_bits(), 0xc4a2_d271);
    assert_eq!(narrow.to_bits(), 0xc4a2_d270, "the two spellings differ here, by design");
}

/// `Road 59`'s last node is `sphere_tank`'s Trail connect, and it is the one point of the stage
/// that misses at 4500: the game has `-1302.576171875`, one ulp above what the dumped monument
/// transform yields.
///
/// It is *not* a spelling bug, and this pins why. The port composes the connect world position from
/// the monument's **world** transform, and for those inputs the exact real sum lands 2.9e-6 below
/// the f32 midpoint — so the port's answer is the correctly rounded one and no reassociation,
/// FMA, quaternion-vs-matrix rotation or `lossyScale` fold can reach the game's value. The inputs
/// themselves differ: `landmarks.json` records `lossyScale` 1.00000012 while the scene dump records
/// `localScale` (1,1,1), which means the monument has a parent, and Unity's `Transform::GetPosition`
/// walks that chain in *local* space. The chain is not in the capture. See PORT-STATUS §E.6.
#[test]
fn the_sphere_tank_connect_sits_on_a_float_rounding_tie() {
    use crate::unity::quat::quat;
    use crate::unity::v3;

    let position = v3(f32::from_bits(0xc49f_d6e5), 11.3128319, 437.860962);
    let rotation = quat(0.0, f32::from_bits(0x3f46_db4f), 0.0, f32::from_bits(0xbf21_386e));
    let local = v3(
        f32::from_bits(0x422f_6666),
        f32::from_bits(0x40db_3334),
        f32::from_bits(0x4171_eb85),
    );

    let ours = position + rotation.rotate_native(local);
    assert_eq!(ours.x.to_bits(), 0xc4a2_d271);

    // The same expression carried in f64: exact for the products, and 1e-13 for the sum against a
    // 6e-5 ulp, so it decides the rounding outright.
    let rotated = rotation.rotate_native(local);
    let exact = position.x as f64 + rotated.x as f64;
    let midpoint = (f32::from_bits(0xc4a2_d271) as f64 + f32::from_bits(0xc4a2_d270) as f64) / 2.0;
    assert!(exact < midpoint, "{exact} is below {midpoint}, so ours is the correctly rounded side");
    assert!(midpoint - exact > 2.5e-6, "and not marginally: {}", midpoint - exact);
}

/// The costmap resolution truncates a float division — 1000 / 7.5 is 133.33, not 134.
#[test]
fn costmap_resolution_truncates() {
    assert_eq!((1000f32 / 7.5) as i32, 133);
    assert_eq!((4500f32 / 7.5) as i32, 600);
}
