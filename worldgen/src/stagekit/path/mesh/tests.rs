use super::*;

use crate::stagekit::path::{PathInterpolator, PathList};
use crate::formats::bake::path_meshes::Template;
use crate::unity::v3;

/// A straight 100 m path along +z, wide enough that one template covers a whole number of segments.
fn straight(length: f32) -> PathList {
    let points: Vec<Vec3> = (0..=10).map(|i| v3(0.0, 0.0, i as f32 * length / 10.0)).collect();
    let mut path = PathInterpolator::new(points);
    // `new` leaves `tangents` empty — the readers set it from the dump — and `GetTangent` indexes it
    // directly, so a fixture that skips this panics rather than returning a wrong answer.
    path.recalculate_tangents();
    path.length = length;
    PathList {
        name: "Road 0".into(),
        path,
        spline: false,
        start: false,
        end: false,
        width: 10.0,
        inner_padding: 0.0,
        outer_padding: 0.0,
        inner_fade: 0.0,
        outer_fade: 0.0,
        random_scale: 0.0,
        mesh_offset: 0.0,
        terrain_offset: 0.0,
        splat: 0,
        topology: 0,
        hierarchy: 1,
    }
}

/// A 9x18 template with one triangle, laid out like `road_9x18_asphalt`: x spans the width, z the
/// length, y flat.
fn template(half_width: f32) -> Template {
    Template {
        name: "test".into(),
        center: v3(0.0, 0.0, 9.0),
        extent: v3(half_width, 0.0, 9.0),
        vertices: vec![v3(-half_width, 0.0, 0.0), v3(half_width, 0.0, 0.0), v3(0.0, 0.0, 18.0)],
        indices: vec![0, 1, 2],
    }
}

/// The chunk count and its stride, which is where an off-by-one in `num2`/`num3` would show.
///
/// `num2 = (int)(Length / (Width/size.x * size.z))` = `(int)(100 / (10/10 * 18))` = 5, and the loop
/// steps 5 at a time, so a 100 m road is one chunk of 5 segments. The width divides exactly on
/// purpose: `10/9 * 18` lands a hair over 20 in double and truncates to 4 (see `create`).
#[test]
fn the_segment_count_comes_off_the_last_templates_box() {
    let list = straight(100.0);
    let templates = [template(5.0)];
    let context = flat_context();
    let sampler = context.sampler(crate::unity::slerp::Model::default(), true);
    let out = create(&list, &templates, 0, &sampler, false, false, false, Options::default(), &|_| 0.0);
    assert_eq!(out.len(), 1, "5 segments at a stride of 5 is one chunk");
    assert_eq!(out[0].vertices.len(), 5 * 3);
    assert_eq!(out[0].indices.len(), 5 * 3);
}

/// Indices are rebased per segment. Without the base every segment would reference the first one's
/// vertices and the collider would be a single triangle repeated in place.
#[test]
fn each_segment_rebases_its_indices() {
    let list = straight(100.0);
    let templates = [template(5.0)];
    let context = flat_context();
    let sampler = context.sampler(crate::unity::slerp::Model::default(), true);
    let out = create(&list, &templates, 0, &sampler, false, false, false, Options::default(), &|_| 0.0);
    assert_eq!(&out[0].indices[0..3], &[0, 1, 2]);
    assert_eq!(&out[0].indices[3..6], &[3, 4, 5]);
    assert_eq!(out[0].indices.iter().max(), Some(&14));
}

/// Vertices come out RELATIVE to `position`, which becomes `transform.position`. A port that emitted
/// world-space vertices AND set the position would double the translation.
#[test]
fn vertices_are_relative_to_the_chunk_position() {
    let list = straight(100.0);
    let templates = [template(5.0)];
    let context = flat_context();
    let sampler = context.sampler(crate::unity::slerp::Model::default(), true);
    let out = create(&list, &templates, 0, &sampler, false, false, false, Options::default(), &|_| 0.0);
    let chunk = &out[0];
    // The chunk sits at the midpoint of its five segments, ~50 m along, and its own vertices
    // straddle zero rather than clustering around 50.
    assert!(chunk.position.z > 40.0 && chunk.position.z < 60.0, "{:?}", chunk.position);
    let far = chunk.vertices.iter().map(|v| v.z.abs()).fold(0.0f32, f32::max);
    assert!(far < 60.0, "relative vertices reach {far}");
}

/// A path too short for a single segment yields nothing rather than dividing by zero. `num2` is an
/// `(int)` truncation, so a short path makes it 0 and `Length / num2` is a division by zero.
#[test]
fn a_path_shorter_than_one_segment_produces_nothing() {
    let list = straight(1.0);
    let templates = [template(5.0)];
    let context = flat_context();
    let sampler = context.sampler(crate::unity::slerp::Model::default(), true);
    assert!(create(&list, &templates, 0, &sampler, false, false, false, Options::default(), &|_| 0.0).is_empty());
}

/// The noise is not optional. `GetRadius` is `lerp(r, r * randomScale, noise)` and evaluates the
/// noise whatever `randomScale` is, so two different noise functions give two different roads even
/// at `randomScale == 0` — which is why `create` takes one rather than defaulting it.
#[test]
fn the_noise_changes_the_width_even_at_zero_random_scale() {
    let list = straight(100.0);
    assert_eq!(list.random_scale, 0.0);
    let templates = [template(5.0)];
    let context = flat_context();
    let sampler = context.sampler(crate::unity::slerp::Model::default(), true);
    let a = create(&list, &templates, 0, &sampler, false, false, false, Options::default(), &|_| 0.0);
    let b = create(&list, &templates, 0, &sampler, false, false, false, Options::default(), &|_| 1.0);
    assert_ne!(a[0].vertices[0].x, b[0].vertices[0].x);
}

/// `.NET`'s `Math.Round(double, int)` is **banker's rounding** — midpoints go to the even digit —
/// while Rust's `f64::round` is half-away-from-zero. `GenerateRiverMeshes` passes 4 digits, so every
/// river vertex lands on one of these, and the two rules disagree on exactly the midpoints.
#[test]
fn rounding_is_to_even_not_away_from_zero() {
    assert_eq!(round(0.00005, 4), 0.0, "a midpoint goes to the EVEN digit, not up");
    assert_eq!(round(0.00015, 4), 0.0002, "and up when the even digit is the higher one");
    assert_eq!(round(0.00016, 4), 0.0002);
    assert_eq!(round(0.00014, 4), 0.0001);
    assert_eq!(round(-0.00005, 4), -0.0);
    // Rust's own rule differs here, which is what makes the transcription load-bearing.
    assert_ne!((0.00005f64 * 10000.0).round() / 10000.0, round(0.00005, 4) as f64);
}

/// `roundVertices` quantises the chunk-LOCAL position, after the origin subtraction.
#[test]
fn round_vertices_quantises_the_relative_position() {
    let list = straight(100.0);
    let templates = [template(5.0)];
    let context = flat_context();
    let sampler = context.sampler(crate::unity::slerp::Model::default(), true);
    let options = Options { scale_width_with_length: false, round_vertices: 4, pivot_aligned: false };
    let out = create(&list, &templates, 0, &sampler, false, false, false, options, &|_| 0.0);
    for vertex in &out[0].vertices {
        for component in [vertex.x, vertex.y, vertex.z] {
            let scaled = component as f64 * 10000.0;
            assert!((scaled - scaled.round()).abs() < 1e-6, "{component} is not on a 4-digit grid");
        }
    }
}

/// `scaleWidthWithLength` reaches `GetRadius` and so the geometry. Rivers set it and roads do not.
#[test]
fn scale_width_with_length_changes_the_geometry() {
    let list = straight(100.0);
    let templates = [template(5.0)];
    let context = flat_context();
    let sampler = context.sampler(crate::unity::slerp::Model::default(), true);
    let plain = create(&list, &templates, 0, &sampler, false, false, false, Options::default(), &|_| 0.0);
    let scaled = create(
        &list,
        &templates,
        0,
        &sampler,
        false,
        false,
        false,
        Options { scale_width_with_length: true, round_vertices: 0, pivot_aligned: false },
        &|_| 0.0,
    );
    // Compared across the whole chunk, not at vertex 0. At distance 0 on a 100 m path `growth` is
    // `lerp(1, 8, 0)` and `taper` is `lerp(3, 1, sqrt(100/100))` — both exactly 1, so the first
    // vertex is identical under either flag and a single-point probe reads as "no effect".
    let differing = plain[0]
        .vertices
        .iter()
        .zip(&scaled[0].vertices)
        .filter(|(a, b)| a.x != b.x)
        .count();
    assert!(differing > 0, "scaleWidthWithLength moved nothing across {} vertices", plain[0].vertices.len());
}

/// A context at height zero everywhere. `snapToTerrain` is off in every test here, so the sampler is
/// only present because `create` takes one — the vertices never read it.
fn flat_context() -> crate::terrain::context::Context {
    let terrain = crate::terrain::Terrain::new(1000, 500.0);
    let cells = (terrain.height_res * terrain.height_res) as usize;
    let splat = (terrain.splat_res * terrain.splat_res) as usize;
    crate::terrain::context::Context {
        terrain,
        height: vec![0; cells],
        topology: vec![0; splat],
        biome: vec![0; splat * 4].into(),
        splat: vec![0; splat * 8],
        placement: None,
        water: None,
        alpha: None,
    }
}
