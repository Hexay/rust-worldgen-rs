use super::*;

fn path(length: f32, nodes: usize) -> PathInterpolator {
    let points: Vec<Vec3> =
        (0..nodes).map(|i| v3(0.0, 0.0, i as f32 * length / (nodes - 1) as f32)).collect();
    let mut path = PathInterpolator::new(points);
    path.recalculate_tangents();
    path.length = length;
    path
}

/// The five `RoadMode` values against the three hierarchies, which is the whole of the road filter.
#[test]
fn road_mode_selects_by_hierarchy() {
    use RoadMode::*;
    let table = [
        (SideRoadOrRingRoad, [true, true, false]),
        (SideRoad, [false, true, false]),
        (RingRoad, [true, false, false]),
        (SideRoadOrDesireTrail, [false, true, true]),
        (DesireTrail, [false, false, true]),
    ];
    for (mode, expected) in table {
        for (hierarchy, want) in expected.iter().enumerate() {
            assert_eq!(mode.accepts(hierarchy as i32), *want, "{mode:?} vs {hierarchy}");
        }
    }
}

/// `zero2` is the FIRST connector minus the SECOND — a difference, and only those two contribute
/// however many there are. Summing all of them, or taking the first two in the other order, gives a
/// monument turned the wrong way round with everything else identical.
#[test]
fn the_axis_is_the_first_two_connectors_subtracted() {
    let one = connectors(&[v3(10.0, 3.0, 0.0), v3(-10.0, 7.0, 0.0), v3(0.0, 0.0, 50.0)]);
    // (10,0,0) - (-10,0,0) = (20,0,0), normalised.
    assert!((one.axis.x - 1.0).abs() < 1e-6, "{:?}", one.axis);
    assert!(one.axis.z.abs() < 1e-6);

    let flipped = connectors(&[v3(-10.0, 7.0, 0.0), v3(10.0, 3.0, 0.0), v3(0.0, 0.0, 50.0)]);
    assert!((flipped.axis.x + 1.0).abs() < 1e-6, "order decides the sign: {:?}", flipped.axis);
}

/// Y is dropped before anything else — every connector goes through `XZ3D` first, so a connector
/// high above the origin does not lengthen `reach`.
#[test]
fn connectors_are_flattened_before_they_are_measured() {
    let flat = connectors(&[v3(3.0, 0.0, 4.0)]);
    let high = connectors(&[v3(3.0, 100.0, 4.0)]);
    assert_eq!(flat.reach, 5.0, "3-4-5");
    assert_eq!(high.reach, flat.reach);
    assert_eq!(high.centroid.y, 0.0);
}

/// The mean is taken only when there is more than one connector, and the empty case must not divide.
#[test]
fn one_connector_is_not_averaged_and_none_does_not_divide() {
    let single = connectors(&[v3(6.0, 0.0, 8.0)]);
    assert_eq!(single.reach, 10.0);
    assert_eq!(single.centroid, v3(6.0, 0.0, 8.0));

    let none = connectors(&[]);
    assert_eq!(none.reach, 0.0);
    assert_eq!(none.centroid, v3(0.0, 0.0, 0.0));
    assert!(none.axis.x.is_finite() && none.axis.y.is_finite() && none.axis.z.is_finite());

    let two = connectors(&[v3(0.0, 0.0, 0.0), v3(10.0, 0.0, 0.0)]);
    assert_eq!(two.centroid, v3(5.0, 0.0, 0.0), "two ARE averaged");
}

/// Two candidates per step, one per facing, and they are the same site.
#[test]
fn every_step_emits_both_facings() {
    let path = path(100.0, 11);
    let mut out = Vec::new();
    candidates(0, &path,Connectors::default(), &mut out);
    assert!(out.len() >= 2);
    assert_eq!(out.len() % 2, 0, "candidates come in pairs");
    // With a zero centroid the position is the midpoint either way, so the pair differs only in
    // rotation — which is what "both facings of the same site" means.
    assert_eq!(out[0].position, out[1].position);
    assert_ne!(out[0].rotation.y, out[1].rotation.y);
    assert_eq!(out[0].path_start_index, out[1].path_start_index);
}

/// `reach` pulls the walk in from both ends AND widens the sampled span, so a monument with distant
/// connectors gets fewer sites on the same road.
#[test]
fn reach_shortens_the_walk() {
    let path = path(100.0, 11);
    let mut near = Vec::new();
    candidates(0, &path,Connectors::default(), &mut near);
    let mut far = Vec::new();
    candidates(0, &path,Connectors { reach: 20.0, ..Connectors::default() }, &mut far);
    assert!(far.len() < near.len(), "{} against {}", far.len(), near.len());
}

/// A road shorter than the margins yields nothing rather than walking backwards.
#[test]
fn a_road_shorter_than_its_margins_yields_nothing() {
    let path = path(8.0, 3);
    let mut out = Vec::new();
    candidates(0, &path,Connectors::default(), &mut out);
    assert!(out.is_empty(), "{} candidates on an 8 m road", out.len());
}

/// `Straighten` replaces the interior nodes and leaves the endpoints alone.
#[test]
fn straighten_flattens_only_the_interior() {
    let mut path = path(100.0, 11);
    // Push one interior node off the line.
    path.points[5] = v3(40.0, 0.0, 50.0);
    let (first, last) = (path.points[2], path.points[8]);
    straighten(&mut path, 2, 8, crate::unity::slerp::Model::default());
    assert_eq!(path.points[2], first, "the endpoints are not moved");
    assert_eq!(path.points[8], last);
    assert!(path.points[5].x.abs() < 1e-4, "the bend is gone: {:?}", path.points[5]);
    // And the node is where a straight lerp puts it.
    assert!((path.points[5].z - 50.0).abs() < 1e-3, "{:?}", path.points[5]);
}

/// The outer loop's four departures from `PlaceMonuments`, checked on the loop rather than argued.
///
/// A prefab whose bounds are a degenerate point placed on flat terrain at the origin: every gate
/// that could reject it is empty, so what remains is the loop's own arithmetic.
mod loop_shape {
    use super::*;
    use crate::stagekit::monument::placement::{Instance, Prefab, World};

    fn prefab() -> Prefab {
        Prefab {
            folder: "assets/bundled/prefabs/autospawn/monument/roadside/".into(),
            bounds: crate::unity::gjk::Bounds { center: v3(0.0, 0.0, 0.0), extents: v3(1.0, 1.0, 1.0) },
            // Tier 1, which `tier_to_mask` turns into topology bit 0x0400_0000 — and the fixture's
            // topology map is filled with exactly that, so all four corners match. Tier 0 masks to
            // ZERO and matches nothing, which rejects every candidate and would have made the loop
            // tests pass for the wrong reason.
            tier: 1,
            priority: 1,
            min_world_size: 0.0,
            lake: None,
            anchors: Vec::new(),
            terrain_filters: Vec::new(),
            terrain_checks: Vec::new(),
            dungeon_entrance: None,
            has_unported_rules: false,
            boat_connects: Vec::new(),
            environment_volumes: Vec::new(),
            environment_volume_checks: Vec::new(),
            height_blend: None,
        }
    }

    fn instance() -> Instance {
        Instance {
            settings: crate::stagekit::monument::score::Settings {
                min_distance_same_type: 0,
                min_distance_different_type: 0,
                distance_same_type: crate::stagekit::monument::score::DistanceMode::Max,
                distance_different_type: crate::stagekit::monument::score::DistanceMode::Max,
            },
            attempts: 0,
            individual_candidates: 8,
            target_count: 0,
            target_count_multiplier: 1.0,
        }
    }

    /// `num15` starts at 0 and the keep test is `if (num15 > 0)`, so a group whose every candidate
    /// scores zero or less places NOTHING. `PlaceMonuments` starts at `int.MinValue` and would keep
    /// the least bad. With priority 0 the base is `100000 * 0^4 == 0` and, with both distance modes
    /// contributing nothing on an empty world, every score is exactly 0.
    #[test]
    fn a_zero_score_is_never_kept() {
        let mut zero = prefab();
        zero.priority = 0;
        let mut seed = 12345u32;
        let out = run_one(&zero, &mut seed);
        assert!(out.placed.is_empty(), "a zero score was kept");
    }

    /// And a positive base is kept, so the test above is about the threshold and not about the
    /// harness failing to place anything at all.
    #[test]
    fn a_positive_score_is_kept() {
        let mut seed = 12345u32;
        let out = run_one(&prefab(), &mut seed);
        assert_eq!(out.placed.len(), 1);
        assert_eq!(out.straightened.len(), 1, "the chosen candidate records its span");
    }

    /// The loop consumes the seed — two rounds of shuffling per group — so a different seed reaches
    /// a different candidate. Without that, the shuffles would be dead code that still compiled.
    #[test]
    fn the_seed_is_consumed_and_changes_the_choice() {
        let mut a = 12345u32;
        let first = run_one(&prefab(), &mut a);
        assert_ne!(a, 12345, "the shuffles drew nothing");

        let mut b = 999u32;
        let second = run_one(&prefab(), &mut b);
        assert_eq!(first.placed.len(), second.placed.len());
        // Same road, same gates; only the permutation differs, so the kept site should too.
        assert_ne!(
            first.placed[0].position, second.placed[0].position,
            "two seeds picked the same site"
        );
    }

    fn run_one(prefab: &Prefab, seed: &mut u32) -> Outcome {
        let road = path(200.0, 21);
        let mut sites = Vec::new();
        candidates(0, &road,Connectors::default(), &mut sites);
        let groups = vec![Group {
            prefab,
            slot: 0,
            scale: v3(1.0, 1.0, 1.0),
            has_dungeon_link: false,
            candidates: sites,
        }];
        let context = flat_context();
        let sampler = context.sampler(crate::unity::slerp::Model::default(), true);
        let placed = crate::stagekit::monument::distanceinfo::Placed::default();
        let filter = crate::prefab::spawnfilter::SpawnFilter::default();
        place(
            &groups,
            &[0],
            &instance(),
            &placed,
            &sampler,
            &filter,
            World { env_volumes: None, boat: None },
            1000.0,
            seed,
            &Default::default(),
            crate::runtime::par::Par::new(2),
            &crate::runtime::profile::Profile::shared(false),
        )
    }

    /// `position_y` is 0 here, not the usual 500: the surface is `position.y + height01 * extent.y`,
    /// so a zero height map puts the ground at `position.y`. With 500 the test road would sit 500 m
    /// underground and `CheckPlacement` would reject every candidate — a green "places nothing" that
    /// said nothing about the loop.
    fn flat_context() -> crate::terrain::context::Context {
        let terrain = crate::terrain::Terrain::new(1000, 0.0);
        let cells = (terrain.height_res * terrain.height_res) as usize;
        let splat = (terrain.splat_res * terrain.splat_res) as usize;
        crate::terrain::context::Context {
            terrain,
            height: vec![0; cells],
            topology: vec![0x0400_0000; splat],
            biome: vec![0; splat * 4].into(),
            splat: vec![0; splat * 8],
            placement: None,
            water: None,
            alpha: None,
        }
    }
}

/// An inverted or out-of-range span is refused rather than indexing past the array. `GetPrevIndex`
/// and `GetNextIndex` are unclamped floors and ceilings of a ratio, so a candidate near either end
/// can name an index the points array does not have.
#[test]
fn straighten_refuses_a_span_it_cannot_walk() {
    let mut path = path(100.0, 11);
    let before = path.points.clone();
    straighten(&mut path, 8, 2, crate::unity::slerp::Model::default());
    straighten(&mut path, -1, 5, crate::unity::slerp::Model::default());
    straighten(&mut path, 2, 99, crate::unity::slerp::Model::default());
    assert_eq!(path.points, before);
}
