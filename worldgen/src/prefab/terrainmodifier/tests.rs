use super::*;
use crate::formats::json;
use crate::unity::v3;
use crate::terrain::Terrain;

fn maps(size: u32) -> (Terrain, Vec<i16>, Vec<i32>, Vec<u8>, Vec<u8>) {
    let terrain = Terrain::new(size, 0.0);
    let height = vec![0i16; terrain.height_len()];
    let topology = vec![0i32; (terrain.splat_res * terrain.splat_res) as usize];
    let splat = vec![0u8; terrain.splat_len()];
    let biome = vec![0u8; (terrain.splat_res * terrain.splat_res) as usize * 6];
    (terrain, height, topology, splat, biome)
}

/// `AddTopology` writes where the fade lerp exceeds a half, so a fade of zero is a hard disc and
/// the stamp is symmetric about the sample point.
#[test]
fn a_zero_fade_topology_stamp_is_a_disc() {
    let (terrain, mut height, mut topology, mut splat, biome) = maps(1000);
    let mut m = Maps {
        terrain: &terrain,
        height: &mut height,
        topology: &mut topology,
        splat: &mut splat,
        alpha: None,
        placement: None,
        biome: &biome,
    };
    let modifier = Modifier {
        kind: Kind::TopologyAdd(1 << 9),
        opacity: 1.0,
        radius: 20.0,
        fade: 0.0,
        world_position: crate::unity::v3(0.0, 0.0, 0.0),
    };
    apply_one(&mut m, &modifier, crate::unity::v3(0.0, 0.0, 0.0), 1.0);

    let res = terrain.splat_res;
    let hit: Vec<(i32, i32)> = (0..res * res)
        .filter(|i| topology[*i as usize] != 0)
        .map(|i| (i % res, i / res))
        .collect();
    assert!(!hit.is_empty(), "a 20 m stamp must cover at least one cell");

    // Every written cell carries the mask and nothing else, and the bounding box is square.
    assert!(hit.iter().all(|(x, z)| topology[(z * res + x) as usize] == 1 << 9));
    let (xs, zs): (Vec<i32>, Vec<i32>) = hit.iter().cloned().unzip();
    let width = xs.iter().max().unwrap() - xs.iter().min().unwrap();
    let depth = zs.iter().max().unwrap() - zs.iter().min().unwrap();
    assert_eq!(width, depth, "a disc's bounding box is square");
}

/// The scale multiplies the radius, not the opacity — a half-scale prefab stamps a quarter of the
/// area, which is what makes the same prefab at two scales two different stamps.
#[test]
fn scale_multiplies_the_radius() {
    let (terrain, mut height, mut topology, mut splat, biome) = maps(1000);
    let modifier = Modifier {
        kind: Kind::TopologyAdd(1),
        opacity: 1.0,
        radius: 40.0,
        fade: 0.0,
        world_position: crate::unity::v3(0.0, 0.0, 0.0),
    };

    let count = |scale: f32, topology: &mut Vec<i32>, height: &mut Vec<i16>, splat: &mut Vec<u8>| {
        topology.iter_mut().for_each(|c| *c = 0);
        let mut m =
            Maps { terrain: &terrain, height, topology, splat, biome: &biome, alpha: None, placement: None };
        apply_one(&mut m, &modifier, crate::unity::v3(0.0, 0.0, 0.0), scale);
        m.topology.iter().filter(|c| **c != 0).count()
    };

    let full = count(1.0, &mut topology, &mut height, &mut splat);
    let half = count(0.5, &mut topology, &mut height, &mut splat);
    assert!(full > half * 3, "half the radius is roughly a quarter of the cells: {full} vs {half}");
}

/// `TerrainSplat.TypeToIndex` only accepts a single-bit id; the composite masks a `SplatMask`
/// carries are not channels.
#[test]
fn only_a_single_bit_splat_id_is_a_channel() {
    assert_eq!(super::splat::channel_of(1), Some(0));
    assert_eq!(super::splat::channel_of(128), Some(7));
    assert_eq!(super::splat::channel_of(138), None);
    assert_eq!(super::splat::channel_of(0), None);
    assert_eq!(super::splat::channel_of(256), None);
}

// ---------------------------------------------------------------------------------------------
// `apply` here is the topology-only entry point, and `terrain()` is at
// 4500 because the disc arithmetic is res-sensitive and 2048 is the res those stages run at.
// ---------------------------------------------------------------------------------------------

fn terrain() -> Terrain {
    Terrain::new(4500, crate::terrain::POSITION_Y)
}

/// `Fade == 0` makes `num3 == num4`, which takes `ApplyFilter`'s second branch: a hard 0/1 on
/// `magnitude < num4`. The caller thresholds at `> 0.5`, so the written set is exactly the cells
/// whose centre is strictly inside the disc — a cell centre landing on the radius is *out*.
#[test]
fn a_zero_fade_disc_is_a_strict_inside_test() {
    let terrain = terrain();
    let res = terrain.splat_res;
    // Centre the disc on a cell centre so the boundary case is exactly representable: cell 1024's
    // centre sits at normalised (1024 + 0.5) / res.
    let norm = (1024.0 + 0.5) / res as f32;
    let radius = 3.0 * terrain.extent.x / res as f32;
    let mut inside = Vec::new();
    apply_filter(&terrain, res, norm, norm, radius, 0.0, |x, z, weight| {
        assert!(weight == 0.0 || weight == 1.0, "a zero fade cannot produce a partial weight");
        if weight > 0.5 {
            inside.push((x - 1024, z - 1024));
        }
    });
    assert!(inside.contains(&(2, 2)), "sqrt(8) < 3 is inside");
    assert!(!inside.contains(&(3, 0)), "a centre exactly on the radius is outside");
    assert!(!inside.contains(&(3, 1)), "sqrt(10) > 3 is outside");
}

/// A non-zero fade takes the first branch, where the weight ramps over `[radius - fade, radius]`.
#[test]
fn a_fade_ramps_between_the_two_radii() {
    let terrain = terrain();
    let res = terrain.splat_res;
    let norm = (1024.0 + 0.5) / res as f32;
    let cell = terrain.extent.x / res as f32;
    let mut partial = 0;
    apply_filter(&terrain, res, norm, norm, 8.0 * cell, 6.0 * cell, |_, _, weight| {
        if weight > 0.0 && weight < 1.0 {
            partial += 1;
        }
    });
    assert!(partial > 0, "a six-cell fade has to leave partially weighted cells");
}

#[test]
fn a_topology_add_ors_its_mask_and_leaves_the_rest_alone() {
    let terrain = terrain();
    let res = terrain.splat_res;
    let mut topology = vec![1i32; (res * res) as usize];
    let modifier = Modifier {
        kind: Kind::TopologyAdd(1 << 10),
        opacity: 1.0,
        radius: 75.0,
        fade: 0.0,
        world_position: v3(0.0, 0.0, 0.0),
    };
    apply(
        &[modifier],
        &terrain,
        res,
        &mut topology,
        v3(0.0, 0.0, 0.0),
        crate::unity::quat::quat(0.0, 0.0, 0.0, 1.0),
        v3(1.0, 1.0, 1.0),
    );
    let written = topology.iter().filter(|&&v| v == 1 | (1 << 10)).count();
    assert!(written > 0);
    assert!(topology.iter().all(|&v| v == 1 || v == 1 | (1 << 10)));
}

/// An unported subclass has to be an error: a silently dropped modifier writes less terrain than
/// the game did, and the layer diff would report that as a porting bug somewhere else.
///
/// All seven real subclasses are ported now — `TerrainCarve` joined once `PlaceMonuments` claimed
/// the alpha map, `TerrainPlacementBlocked` once the decor placers claimed the placement map — so
/// the guard is pinned against a name the game does not have.
#[test]
fn an_unported_subclass_is_an_error() {
    let value = json::parse(r#"[{"$type":"TerrainInvented","worldPosition":[0,0,0]}]"#).unwrap();
    let error = read(value.array()).unwrap_err();
    assert!(error.contains("TerrainInvented"), "{error}");
}

/// `TerrainPlacementBlocked` -> `SetBlocked`: a bare `lerp > 0.5f` on the filter value, with no
/// `Opacity` anywhere. The `Opacity: 0` here would zero any other modifier's write.
#[test]
fn placement_blocked_ignores_opacity_and_only_ever_sets() {
    let (terrain, mut height, mut topology, mut splat, biome) = maps(1000);
    let res = terrain.splat_res as usize;
    let mut placement = vec![false; res * res];
    placement[0] = true;

    let value =
        json::parse(r#"[{"$type":"TerrainPlacementBlocked","Opacity":0.0,"Radius":40.0,"Fade":0.0}]"#)
            .unwrap();
    let modifiers = read(value.array()).expect("ported");

    let mut m = Maps {
        terrain: &terrain,
        height: &mut height,
        topology: &mut topology,
        splat: &mut splat,
        biome: &biome,
        alpha: None,
        placement: Some(&mut placement),
    };
    apply_one(&mut m, &modifiers[0], crate::unity::v3(0.0, 0.0, 0.0), 1.0);

    assert!(placement.iter().any(|&b| b), "Opacity 0 must not suppress the write");
    assert!(placement.iter().any(|&b| !b), "the disc must be bounded");
    assert!(placement[0], "a set cell is never cleared");
}

/// `TerrainMeta.PlacementMap` is allocated part-way through a run and the C# guard is `if ((bool)`
/// on the map itself, so an absent map is a modifier that legitimately does nothing — unlike
/// `Maps::alpha`, where absent means the capture is thin and skipping would lose a real write.
#[test]
fn placement_blocked_is_a_no_op_when_the_map_is_absent() {
    let (terrain, mut height, mut topology, mut splat, biome) = maps(1000);
    let value =
        json::parse(r#"[{"$type":"TerrainPlacementBlocked","Radius":40.0,"Fade":0.0}]"#).unwrap();
    let modifiers = read(value.array()).expect("ported");
    let mut m = Maps {
        terrain: &terrain,
        height: &mut height,
        topology: &mut topology,
        splat: &mut splat,
        biome: &biome,
        alpha: None,
        placement: None,
    };
    apply_one(&mut m, &modifiers[0], crate::unity::v3(0.0, 0.0, 0.0), 1.0);
    assert!(topology.iter().all(|&v| v == 0), "it must not fall through to another map");
}

/// `TerrainCarve` lowers the alpha map towards zero and touches nothing else. `Maps::alpha` being
/// `None` is what a caller that cannot take the write says, and it must be loud.
#[test]
fn a_carve_lowers_alpha_and_leaves_every_other_map_alone() {
    let terrain = Terrain::new(1000, crate::terrain::POSITION_Y);
    let (mut height, mut topology, mut splat) =
        (vec![0i16; terrain.height_len()], vec![0i32; terrain.splat_len()], vec![0u8; terrain.splat_len() * 8]);
    let biome = vec![0u8; terrain.splat_len() * 5];
    let mut alpha = vec![255u8; terrain.splat_len()];
    let modifier = Modifier {
        kind: Kind::Carve,
        opacity: 1.0,
        radius: 40.0,
        fade: 0.0,
        world_position: crate::unity::v3(0.0, 0.0, 0.0),
    };
    let mut maps = Maps {
        terrain: &terrain,
        height: &mut height,
        topology: &mut topology,
        splat: &mut splat,
        biome: &biome,
        alpha: Some(&mut alpha),
        placement: None,
    };
    apply_one(&mut maps, &modifier, crate::unity::v3(0.0, 0.0, 0.0), 1.0);
    assert!(alpha.contains(&0), "the disc must be carved to zero");
    assert!(alpha.contains(&255), "outside the disc must be untouched");
    assert!(topology.iter().all(|&t| t == 0) && height.iter().all(|&h| h == 0));
}

#[test]
fn grass_and_forest_skip_ocean_and_oceanside_cells_other_splats_do_not() {
    let paint = |id: i32, topology_bits: i32| {
        let (terrain, mut height, mut topology, _, biome) = maps(1000);
        let mut splat = vec![0u8; terrain.splat_len() * 8];
        topology.iter_mut().for_each(|t| *t = topology_bits);
        let mut m = Maps {
            terrain: &terrain,
            height: &mut height,
            topology: &mut topology,
            splat: &mut splat,
            biome: &biome,
            alpha: None,
            placement: None,
        };
        let modifier =
            Modifier { kind: Kind::SplatSet(id), opacity: 1.0, radius: 20.0, fade: 2.0, world_position: v3(0.0, 0.0, 0.0) };
        apply_one(&mut m, &modifier, v3(0.0, 0.0, 0.0), 1.0);
        splat.iter().any(|&b| b != 0)
    };
    assert!(!paint(16, 256) && !paint(32, 128), "Grass/Forest must not paint Oceanside/Ocean");
    assert!(paint(16, 1 << 9), "Grass paints off the coast");
    assert!(paint(4, 256), "Sand is not gated");
}

#[test]
fn a_topology_type_reads_as_a_name_list_or_an_integer() {
    let value = json::parse(
        r#"[{"$type":"TerrainTopologyAdd","TopologyType":"Monument","Radius":75.0,
             "Fade":0.0,"Opacity":1.0,"worldPosition":[0,0,0]},
            {"$type":"TerrainTopologySet","TopologyType":"6","Radius":1.0,
             "Fade":0.0,"Opacity":1.0,"worldPosition":[0,0,0]}]"#,
    )
    .unwrap();
    let modifiers = read(value.array()).unwrap();
    assert_eq!(modifiers[0].kind, Kind::TopologyAdd(1 << 10));
    assert_eq!(modifiers[1].kind, Kind::TopologySet(6));
    assert_eq!(modifiers[0].radius, 75.0);
}
