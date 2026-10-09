use super::*;
use crate::terrain::sample::SHORT_2_FLOAT;
use crate::unity::slerp;
use crate::terrain::waterlevel::{map_height, OCEAN_LEVEL};
use crate::terrain::{Terrain, POSITION_Y};

const SIZE: u32 = 1000;

/// A world whose height map is flat at `height01` and whose water map is flat at `water01`, both in
/// the `0..1` the maps store. `POSITION_Y` is -500 over an extent of 1000, so `0.5` is sea level.
struct Flat {
    terrain: Terrain,
    height: Vec<i16>,
    water: Vec<i16>,
    topology: Vec<i32>,
    biome: Vec<u8>,
    splat: Vec<u8>,
}

fn short(value01: f32) -> i16 {
    (value01 / SHORT_2_FLOAT) as i16
}

impl Flat {
    fn new(height01: f32, water01: f32, topology: i32) -> Flat {
        let terrain = Terrain::new(SIZE, POSITION_Y);
        Flat {
            height: vec![short(height01); terrain.height_len()],
            water: vec![short(water01); terrain.height_len()],
            topology: vec![topology; terrain.splat_len()],
            biome: vec![0; terrain.splat_len() * crate::terrain::BIOME_CHANNELS],
            splat: vec![0; terrain.splat_len() * crate::terrain::SPLAT_CHANNELS],
            terrain,
        }
    }

    fn sampler(&self) -> Sampler<'_> {
        Sampler {
            terrain: &self.terrain,
            height: &self.height,
            topology: &self.topology,
            biome: &self.biome,
            splat: &self.splat,
            placement: None,
            slerp: slerp::Model::default(),
            wide_normals: true,
            disc: Default::default(),
        }
    }
}

/// Sea level is 0.5 in map units; 0.49 of 1000 m is 10 m of terrain below it, comfortably past the
/// 4 m the gate asks for.
#[test]
fn deep_water_is_navigable_and_dry_land_is_not() {
    let deep = Flat::new(0.49, 0.5, 0);
    let (map, res) = costmap(&deep.sampler(), &deep.water, BOAT_DEPTH);
    assert_eq!(res, (SIZE as f32 / 7.5) as i32, "res is World.Size / 7.5, truncated");
    assert!(map.iter().all(|c| *c == 1), "10 m of water should be navigable everywhere");

    // 2 m of water is water, and still under the 4 m draught.
    let shallow = Flat::new(0.498, 0.5, 0);
    let (map, _) = costmap(&shallow.sampler(), &shallow.water, BOAT_DEPTH);
    assert!(map.iter().all(|c| *c == i32::MAX), "2 m of water is under the 4 m draught");

    let land = Flat::new(0.6, 0.5, 0);
    let (map, _) = costmap(&land.sampler(), &land.water, BOAT_DEPTH);
    assert!(map.iter().all(|c| *c == i32::MAX), "terrain above the water is never navigable");
}

/// `array[j, i]` is `[x, z]`, and C# lays a rectangular array out row-major — so the flat index is
/// `x * res + z`. A transposed costmap is invisible on any symmetric world, which is why this one
/// is deep on exactly one half of the x axis and dry on the other.
#[test]
fn the_costmap_is_indexed_x_then_z() {
    let mut world = Flat::new(0.6, 0.5, 0);
    let res = world.terrain.height_res;
    for z in 0..res {
        for x in 0..res {
            // Deep only in the low-x half. If the builder transposed, the boundary would run along
            // z instead and the assertions below would both fail.
            if x < res / 2 {
                world.height[(z * res + x) as usize] = short(0.49);
            }
        }
    }
    let (map, cres) = costmap(&world.sampler(), &world.water, BOAT_DEPTH);
    let at = |x: i32, z: i32| map[(x * cres + z) as usize];
    assert_eq!(at(1, cres - 2), 1, "low x is deep at every z");
    assert_eq!(at(cres - 2, 1), i32::MAX, "high x is dry at every z");
}

/// The ocean clause: a water map reading below `OCEAN_LEVEL` is lifted to it, but only where the
/// topology says `Ocean | Oceanside`. Without the clause a sub-zero water map would read as no
/// water at all and the whole ocean would be unnavigable.
#[test]
fn the_ocean_clause_needs_both_a_low_water_map_and_the_topology_bit() {
    let at = crate::unity::v3(0.0, 0.0, 0.0);
    // Water map at 0.4 => -100 m, well below the ocean level of 0.
    let without = Flat::new(0.3, 0.4, 0);
    assert!(crate::terrain::waterlevel::level(&without.sampler(), &without.water, at) < OCEAN_LEVEL);

    let with = Flat::new(0.3, 0.4, 0x80);
    assert_eq!(crate::terrain::waterlevel::level(&with.sampler(), &with.water, at), OCEAN_LEVEL);

    let oceanside = Flat::new(0.3, 0.4, 0x100);
    assert_eq!(crate::terrain::waterlevel::level(&oceanside.sampler(), &oceanside.water, at), OCEAN_LEVEL);

    // A bit outside the 384 mask must not trigger it.
    let other = Flat::new(0.3, 0.4, 0x40000);
    assert!(crate::terrain::waterlevel::level(&other.sampler(), &other.water, at) < OCEAN_LEVEL);

    // And a water map ALREADY above the ocean level is returned untouched even with the bit set —
    // the clause is `num < num2`, not an unconditional clamp.
    let high = Flat::new(0.3, 0.6, 0x80);
    assert!(crate::terrain::waterlevel::level(&high.sampler(), &high.water, at) > OCEAN_LEVEL);
}

/// The water map and the height map read the same four cells with the same weights — the two edge
/// conventions coincide — but the water map's three `Mathf.Lerp` calls narrow the upper row where
/// the height map's single wide expression does not.
///
/// So the two are *nearly* the same function, which is the dangerous kind of difference: a flat or
/// linear field cannot tell them apart, and neither can any spot check. This searches a hashed
/// field for a separating input, and fails if it cannot find one — which is what would happen if
/// somebody "simplified" `waterlevel::map_height` into a call to the height sampler.
#[test]
fn the_water_sampler_is_not_the_height_sampler() {
    let mut world = Flat::new(0.5, 0.5, 0);
    let res = world.terrain.height_res;
    for z in 0..res {
        for x in 0..res {
            // A cheap hash, so the field is curved rather than planar. A bilinear blend of four
            // collinear corners rounds identically under both spellings.
            let h = (x as u32).wrapping_mul(2_654_435_761) ^ (z as u32).wrapping_mul(0x9E37_79B9);
            let value = short(0.45 + 0.1 * ((h >> 8) & 0xffff) as f32 / 65535.0);
            world.height[(z * res + x) as usize] = value;
            world.water[(z * res + x) as usize] = value;
        }
    }
    let sampler = world.sampler();

    let mut agreed = 0usize;
    let mut differed = 0usize;
    for step in 0..4000i32 {
        // An irrational-ish stride, to land off the cell centres where the weights are 0 or 1.
        let norm = 0.13 + step as f32 * 0.000_197;
        let at = crate::unity::v3(
            crate::terrain::sample::denormalize_x(&world.terrain, norm),
            0.0,
            crate::terrain::sample::denormalize_z(&world.terrain, norm * 0.61),
        );
        let ours = map_height(&sampler, &world.water, at).to_bits();
        let height = sampler.get_height(at).to_bits();
        if ours == height {
            agreed += 1;
        } else {
            differed += 1;
        }
    }
    assert!(
        differed > 0,
        "the water sampler agreed with the height sampler on all {agreed} samples — it has been \
         unified with it, but TerrainWaterMap narrows the upper row and HeightMapData does not"
    );
    // They must still be the *same* function to within a rounding step, or the addressing moved.
    assert!(agreed > differed, "agreed {agreed}, differed {differed} — this is more than a rounding difference");
}

#[test]
fn the_eight_targets_are_the_corners_and_the_edge_midpoints() {
    let targets = edge_targets(133);
    assert_eq!(targets.len(), 8);
    assert_eq!(targets[0], point(0, 0));
    assert_eq!(targets[7], point(132, 132));
    // Every target is on an edge, and none is the interior centre.
    assert!(targets.iter().all(|p| p.x == 0 || p.x == 132 || p.y == 0 || p.y == 132));
    assert!(!targets.contains(&point(66, 66)));
}

/// The gate as a whole: a connect sitting in open water reaches the edge, and one sitting in a
/// lagoon walled off by land does not.
#[test]
fn a_walled_off_connect_is_rejected_and_an_open_one_is_not() {
    let mut world = Flat::new(0.49, 0.5, 0);
    let res = world.terrain.height_res;
    // A ring of land around the middle of the map, thick enough to survive the 7.5 m downsample.
    for z in 0..res {
        for x in 0..res {
            let (dx, dz) = ((x - res / 2) as f32, (z - res / 2) as f32);
            let radius = (dx * dx + dz * dz).sqrt();
            if (res as f32 * 0.12..res as f32 * 0.2).contains(&radius) {
                world.height[(z * res + x) as usize] = short(0.6);
            }
        }
    }
    let sampler = world.sampler();
    let boat = BoatPath::new(Some(&world.water));
    let identity = crate::unity::quat::IDENTITY;
    let one = crate::unity::v3(1.0, 1.0, 1.0);
    let origin = crate::unity::v3(0.0, 0.0, 0.0);

    let inside = boat.accepts(&sampler, &[origin], origin, identity, one);
    assert!(!inside, "a connect inside the walled lagoon cannot reach the map edge");
    assert_eq!(boat.rejected(), 1);
    assert_eq!(boat.evaluated(), 1);

    // Outside the ring, in the open water that touches the edge.
    let outside = crate::unity::v3(450.0, 0.0, 450.0);
    assert!(boat.accepts(&sampler, &[origin], outside, identity, one), "open water reaches the edge");
    assert_eq!(boat.rejected(), 1, "the accepted candidate must not be counted as a rejection");
    assert_eq!(boat.evaluated(), 2, "but it must still be counted as evaluated");
}

/// No water map is UNTESTED, not "no water anywhere" — the latter would reject every candidate and
/// read exactly like a gate that works.
#[test]
fn a_missing_water_map_over_accepts_and_says_so() {
    let world = Flat::new(0.6, 0.5, 0);
    let boat = BoatPath::new(None);
    let origin = crate::unity::v3(0.0, 0.0, 0.0);
    assert!(boat.accepts(
        &world.sampler(),
        &[origin],
        origin,
        crate::unity::quat::IDENTITY,
        crate::unity::v3(1.0, 1.0, 1.0)
    ));
    assert_eq!(boat.skipped(), 1);
    assert_eq!(boat.rejected(), 0);
}

/// A prefab with no Boat connect never reaches the pathfinder, so it never pays for a costmap.
#[test]
fn a_prefab_without_a_boat_connect_never_builds_a_costmap() {
    let world = Flat::new(0.6, 0.5, 0);
    let boat = BoatPath::new(None);
    assert!(boat.accepts(
        &world.sampler(),
        &[],
        crate::unity::v3(0.0, 0.0, 0.0),
        crate::unity::quat::IDENTITY,
        crate::unity::v3(1.0, 1.0, 1.0)
    ));
    assert_eq!(boat.skipped(), 0, "an empty connect list is not an untested gate");
}

#[test]
fn read_connects_keeps_only_boats_and_reads_the_local_position() {
    let json = r#"[
        {"Type": "Road", "$localPosition": {"x": 1.0, "y": 2.0, "z": 3.0}},
        {"Type": "Boat", "$localPosition": {"x": 4.0, "y": 5.0, "z": 6.0},
                         "$rootPosition":  {"x": 9.0, "y": 9.0, "z": 9.0}},
        {"Type": "Boat", "$localPosition": {"x": -7.0, "y": 0.0, "z": 8.0}}
    ]"#;
    let value = crate::formats::json::parse(json).unwrap();
    let connects = read_connects(value.array()).unwrap();
    assert_eq!(connects.len(), 2);
    assert_eq!(connects[0], crate::unity::v3(4.0, 5.0, 6.0), "$localPosition, not $rootPosition");
    assert_eq!(connects[1], crate::unity::v3(-7.0, 0.0, 8.0));

    let missing = crate::formats::json::parse(r#"[{"Type": "Boat"}]"#).unwrap();
    assert!(read_connects(missing.array()).is_err(), "a Boat connect with no position is not zero");
}
