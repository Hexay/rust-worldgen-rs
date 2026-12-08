use super::couple::try_get_nearest_distance;
use super::{evaluate, lift_at, runs, wrap_index, RailLift};
use crate::math::mathx::{float2short_mono, short2float};
use crate::stagekit::path::{PathInterpolator, PathList};
use crate::unity::{v2, v3};

fn straight_rail(nodes: usize, spacing: f32) -> PathList {
    let points = (0..nodes).map(|i| v3(i as f32 * spacing, 10.0, 0.0)).collect();
    let mut path = PathInterpolator::new(points);
    path.recalculate_tangents();
    PathList {
        name: "Rail".into(),
        path,
        spline: false,
        start: false,
        end: false,
        width: 4.0,
        inner_padding: 0.5,
        outer_padding: 1.0,
        inner_fade: 1.0,
        outer_fade: 8.0,
        random_scale: 1.0,
        mesh_offset: 0.0,
        terrain_offset: -0.125,
        splat: 0,
        topology: 0,
        hierarchy: 0,
    }
}

fn lift_over(rail: PathList) -> RailLift {
    let count = rail.path.points.len();
    let length = rail.path.length;
    RailLift {
        distances: (0..count).map(|i| (length as f64 * i as f64 / (count - 1) as f64) as f32).collect(),
        lift: vec![0.0; count],
        min: v2(0.0, 0.0),
        max: v2(0.0, 0.0),
        samples: Vec::new(),
        needs: Vec::new(),
        caps: Vec::new(),
        filled: false,
        rail,
    }
}

/// `store_raise` replays `RaiseHeight` as `Max(F2S(s), F2S(S2F(dst)))`; the C# is
/// `F2S(Max(S2F(dst), s))`. Equal for every height a map holds and every candidate around it.
#[test]
fn raise_store_matches_the_literal_raise() {
    for stored in 0..=32766i16 {
        let current = short2float(stored);
        for delta in [-1e-4f32, -3e-5, -1e-7, 0.0, 1e-7, 3e-5, 1e-4] {
            let candidate = (current + delta).clamp(0.0, 1.0);
            let literal = float2short_mono(current.max(candidate));
            let replayed = float2short_mono(candidate).max(float2short_mono(current));
            assert_eq!(literal, replayed, "stored {stored} candidate {candidate}");
        }
    }
}

#[test]
fn wrap_index_wraps_only_a_circular_rail() {
    let open = lift_over(straight_rail(5, 10.0));
    assert_eq!(wrap_index(&open, -1), None);
    assert_eq!(wrap_index(&open, 5), None);
    assert_eq!(wrap_index(&open, 4), Some(4));

    let mut ring = straight_rail(5, 10.0);
    ring.path.points[4] = ring.path.points[0];
    let ring = lift_over(PathList { path: PathInterpolator::new(ring.path.points), ..ring });
    assert!(ring.rail.path.circular);
    // The closing node duplicates node 0, so the ring has 4 distinct indices.
    assert_eq!(wrap_index(&ring, -1), Some(3));
    assert_eq!(wrap_index(&ring, 4), Some(0));
}

/// Each lifted stretch takes one unlifted neighbour on either side, except past the open ends.
#[test]
fn runs_pad_lifted_stretches_with_their_neighbours() {
    let mut lift = lift_over(straight_rail(6, 10.0));
    lift.lift = vec![0.0, 1.0, 1.0, 0.0, 0.0, 1.0];
    let mut out = Vec::new();
    runs::add_runs(&lift, &mut out);
    let xs: Vec<Vec<f32>> = out.iter().map(|r| r.path.points.iter().map(|p| p.x).collect()).collect();
    assert_eq!(xs, vec![vec![0.0, 10.0, 20.0, 30.0], vec![40.0, 50.0]]);
}

/// One need spreads as a plateau of `PlateauDistance` then a `MaxGrade` ramp scaled by
/// `SleeperZone` — 7.5 + 1.5 * 2 / 0.02 = 157.5 m for a 2 m need.
#[test]
fn a_need_ramps_out_from_a_plateau() {
    let mut lift = lift_over(straight_rail(101, 4.0));
    lift.needs.push(v2(200.0, 2.0));
    evaluate(&mut lift);
    assert_eq!(lift.lift[50], 2.0);
    assert_eq!(lift.lift[49], 2.0, "inside the 7.5 m plateau");
    assert!(lift.lift[45] < 2.0 && lift.lift[45] > 0.0);
    assert_eq!(lift.lift[10], 0.0, "160 m away, past the 157.5 m ramp");
    assert!(lift.lift[11] > 0.0, "156 m away, inside it");
    assert_eq!(lift_at(&lift, 200.0), 2.0);
}

/// A cap below the need pulls the lift down to `cap + MaxGrade * distance`.
#[test]
fn a_cap_bounds_the_lift_by_grade() {
    let mut lift = lift_over(straight_rail(101, 4.0));
    lift.needs.push(v2(200.0, 2.0));
    lift.caps.push(v2(180.0, 0.0));
    evaluate(&mut lift);
    assert_eq!(lift.lift[45], 0.0);
    assert_eq!(lift.lift[50], (0.02f32 as f64 * 20.0) as f32);
    assert_ne!(lift.lift[50], 2.0);
}

/// End to end on a synthetic map: a 0.6 m ridge across a rail laid on flat ground. No oracle
/// (size 1000 has no rails); this pins the direction of every effect, not its bits.
#[test]
fn a_ridge_lifts_the_rail_and_raises_an_embankment() {
    use super::{create_lift, fill_under_rails, lift_rails, Env};
    use crate::math::mathx::float2short_mono;
    use crate::runtime::par::Par;
    use crate::stagekit::terrain_carve::HeightMap;
    use crate::terrain::context::Context;
    use crate::terrain::sample::{coordinate, denormalize_x};
    use crate::terrain::Terrain;
    use crate::unity::slerp;

    let terrain = Terrain::new(1000, -500.0);
    let res = terrain.height_res;
    let flat = float2short_mono(0.5);
    let ridge = float2short_mono(0.5006);
    let mut height = vec![flat; (res * res) as usize];
    for z in 0..res {
        for x in 0..res {
            if denormalize_x(&terrain, coordinate(x, res)).abs() < 4.0 {
                height[(z * res + x) as usize] = ridge;
            }
        }
    }
    let splat = terrain.splat_res as usize;
    let input = Context {
        terrain: Terrain::new(1000, -500.0),
        height: height.clone(),
        topology: vec![0; splat * splat],
        biome: std::sync::Arc::new(vec![0; splat * splat * 4]),
        splat: vec![0; splat * splat * 8],
        placement: None,
        water: None,
        alpha: None,
    };
    let par = Par::new(1);
    let noise = |_: f32| 1.0f32;
    let env = Env { input: &input, par: &par, topology: input.sampler(slerp::Model::default(), false), noise: &noise };

    let mut rail = straight_rail(101, 4.0);
    for point in &mut rail.path.points {
        point.x -= 200.0;
        point.y = 0.0;
    }
    rail.path.recalculate_tangents();
    let mut map = HeightMap::new(&terrain, &height);
    let mut lifts = vec![create_lift(&env, &map, rail)];
    assert!(!lifts[0].needs.is_empty(), "the ridge pokes through the rail");
    lift_rails(&env, &mut map, &mut lifts);
    fill_under_rails(&env, &mut map, &mut lifts);

    let crest = lifts[0].rail.path.points[50].y;
    assert!(crest > 0.5 && crest < 0.7, "lifted over the 0.6 m ridge: {crest}");
    assert_eq!(lifts[0].rail.path.points[0].y, 0.0, "200 m out, beyond the 52.5 m ramp");
    let out = map.into_height();
    assert!(out.iter().zip(&height).all(|(after, before)| after >= before), "raise-only");
    let raised = out.iter().zip(&height).filter(|(after, before)| after > before).count();
    assert!(raised > 0, "an embankment under the lifted run");
}

#[test]
fn nearest_distance_is_measured_along_the_other_rail() {
    let lift = lift_over(straight_rail(11, 10.0));
    assert_eq!(try_get_nearest_distance(&lift, v3(35.0, 0.0, 2.0), 3.0), Some(35.0));
    assert_eq!(try_get_nearest_distance(&lift, v3(35.0, 0.0, 4.0), 3.0), None);
}
