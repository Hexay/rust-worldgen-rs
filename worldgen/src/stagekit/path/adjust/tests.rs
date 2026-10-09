use super::*;
use crate::terrain::sample::{self, Sampler};

#[test]
fn magnitude_2d_narrows_the_sum_before_the_square_root() {
    // `Mathf.Sqrt` takes a float, so the sum of squares rounds first. `Vector3.magnitude`'s
    // `Math.Sqrt` does not, and at this point the two answers are a whole ulp apart.
    let v = v3(2014.590576171875, 0.0, -403.3975830078125);
    assert_eq!(v.magnitude_2d(), 2054.58154296875);
    assert_eq!(v.magnitude(), 2054.581298828125);
    // y is dropped, not squared.
    assert_eq!(v3(3.0, 4000.0, 4.0).magnitude_2d(), 5.0);
}

/// Interchanging `Magnitude2D` with a wide root is a real bug, so find a pair where they disagree
/// rather than asserting they might.
#[test]
fn magnitude_2d_disagrees_with_the_wide_root() {
    let wide = |v: Vec3| ((v.x as f64 * v.x as f64) + (v.z as f64 * v.z as f64)).sqrt() as f32;
    let disagreement = (1..200_000)
        .map(|i| v3(1.0 + i as f32 * 1e-4, 0.0, 0.5 + i as f32 * 3e-5))
        .find(|v| v.magnitude_2d() != wide(*v));
    assert!(disagreement.is_some(), "the two spellings never diverged — the test proves nothing");
}

#[test]
fn set_splat_rescales_the_other_channels_to_keep_the_cell_summing_to_one() {
    let mut splat = vec![0u8; SPLAT_CHANNELS];
    splat[0] = 255; // all Dirt

    set_splat(&mut splat, 1, 0, 0, 7, 0.5);
    assert_eq!(splat[7], splatmap::float2byte(0.5, Eval::Mono));
    // Dirt was 1.0, so (1 - 0.5) / (1 - 0.0) halves it.
    let halved = splatmap::float2byte(0.5 * splatmap::byte2float(255), Eval::Mono);
    assert_eq!(splat[0], halved);
}

#[test]
fn set_splat_with_zero_weight_is_not_a_no_op() {
    let mut splat = vec![0u8; SPLAT_CHANNELS];
    splat[7] = 128;
    splat[0] = 127;

    set_splat(&mut splat, 1, 0, 0, 7, 0.0);
    assert_eq!(splat[7], 0);
    // The other seven scale up by 1 / (1 - old) rather than staying put.
    let scale = 1.0 / (1.0 - splatmap::byte2float(128));
    let scaled = splatmap::float2byte(scale * splatmap::byte2float(127), Eval::Mono);
    assert_eq!(splat[0], scaled);
}

#[test]
fn a_channel_already_saturated_is_skipped_whole() {
    let mut splat = vec![0u8; SPLAT_CHANNELS];
    splat[7] = 255;
    splat[0] = 40;

    set_splat(&mut splat, 1, 0, 0, 7, 0.25);
    assert_eq!(splat[7], 255);
    assert_eq!(splat[0], 40);
}

#[test]
fn the_quad_rasteriser_covers_a_degenerate_cross_section() {
    // Both cross-sections collapsed onto one cell: the quad still has to paint that cell once.
    let terrain = Terrain::new(1000, crate::terrain::POSITION_Y);
    let point = v3(0.0, 0.0, 0.0);
    let mut visits = Vec::new();
    for_each_quad(&terrain, terrain.splat_res, point, point, point, point, |x, z| {
        visits.push((x, z))
    });
    assert_eq!(visits.len(), 1);
}

#[test]
fn the_cell_centre_round_trips_through_index() {
    for x in [0, 1, 1023, 2047] {
        assert_eq!(sample::index(coordinate(x, 2048), 2048), x);
    }
}

/// The quad rasteriser visits a cell inside both triangles exactly once — the splat writes are
/// not idempotent, so a double visit would be a different map.
///
/// It is also winding-sensitive: both triangles use `(e0 | e1 | e2) >= 0`, so a quad wound the
/// other way covers nothing at all. That is the game's behaviour, not a transcription slip, and a
/// stage that hands `ForEach` its corners in the wrong order silently paints nothing.
#[test]
fn quad_visits_each_cell_once() {
    let terrain = Terrain::new(4000, crate::terrain::POSITION_Y);
    let res = terrain.splat_res;
    let height = vec![0i16; terrain.height_len()];
    let topology = vec![0i32; terrain.splat_len()];
    let biome = vec![0u8; terrain.splat_len() * crate::terrain::BIOME_CHANNELS];
    let splat = vec![0u8; terrain.splat_len() * SPLAT_CHANNELS];
    let sampler = Sampler {
        terrain: &terrain,
        height: &height,
        topology: &topology,
        biome: &biome,
        splat: &splat,
        placement: None,
        slerp: slerp::Model::default(),
        wide_normals: true,
        disc: Default::default(),
    };

    let corners = [
        v3(-100.0, 0.0, 100.0),
        v3(-100.0, 0.0, -100.0),
        v3(100.0, 0.0, 100.0),
        v3(100.0, 0.0, -100.0),
    ];

    let quad = |c: [Vec3; 4], f: &mut dyn FnMut(i32, i32)| {
        for_each_quad(sampler.terrain, res, c[0], c[1], c[2], c[3], &mut *f)
    };

    let mut seen = std::collections::HashMap::new();
    quad(corners, &mut |x, z| *seen.entry((x, z)).or_insert(0) += 1);
    assert!(!seen.is_empty());
    assert!(seen.values().all(|count| *count == 1), "a cell was visited twice");

    let mut reversed = 0usize;
    quad([corners[1], corners[0], corners[3], corners[2]], &mut |_, _| reversed += 1);
    assert_eq!(reversed, 0, "the opposite winding must cover nothing");
}
