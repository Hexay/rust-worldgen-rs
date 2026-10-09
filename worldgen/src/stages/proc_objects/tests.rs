use super::alpha::cross_check;
use super::raster::{self, Cell};
use super::*;
use crate::terrain::splatmap::{self, Eval};

fn visited(v0: Cell, v1: Cell, v2: Cell, v3: Cell) -> Vec<(i32, i32)> {
    let mut out = Vec::new();
    raster::for_each(v0, v1, v2, v3, |x, z| out.push((x, z)));
    out
}

const fn c(x: i32, y: i32) -> Cell {
    Cell { x, y }
}

#[test]
fn an_axis_aligned_quad_covers_its_inclusive_box_exactly_once() {
    // The `AddToAlphaMap` winding: (-1,-1) (+1,-1) (-1,+1) (+1,+1) in extent units, so v0..v3 come
    // out as the corners in that order and the two triangles meet on the v1-v2 diagonal.
    let cells = visited(c(3, 5), c(7, 5), c(3, 9), c(7, 9));
    let mut expected: Vec<(i32, i32)> = Vec::new();
    for y in 5..=9 {
        for x in 3..=7 {
            expected.push((x, y));
        }
    }
    assert_eq!(cells, expected);
}

#[test]
fn a_degenerate_quad_still_writes_its_one_cell() {
    // Every `AddToAlphaMap` bound is a few metres and the alpha map is ~2 m per cell, so a small
    // one collapses to a single index. The edge functions are all zero there, and `>= 0` visits it.
    assert_eq!(visited(c(11, 11), c(11, 11), c(11, 11), c(11, 11)), vec![(11, 11)]);
}

#[test]
fn a_rotated_quad_visits_a_strict_subset_of_its_bounding_box() {
    let cells = visited(c(0, 4), c(4, 0), c(4, 8), c(8, 4));
    assert!(cells.contains(&(4, 4)), "the centre is inside the diamond");
    assert!(!cells.contains(&(0, 0)), "a bounding-box corner is outside the diamond");
    assert!(cells.len() < 9 * 9);
    // z outer, x inner, and each cell at most once — the delegate is a store, but a doubled visit
    // would mean the two triangles overlap, which would move `writes` against the trace.
    let mut sorted = cells.clone();
    sorted.sort_by_key(|&(x, y)| (y, x));
    sorted.dedup();
    assert_eq!(sorted, cells);
}

#[test]
fn set_alpha_of_zero_is_the_byte_zero() {
    // `SetAlpha(x, z, 0f)` is `dst[..] = BitUtility.Float2Byte(0f)`. Derived, not assumed: the
    // quantiser truncates and has no clamp, so the constant is worth reading off the ported one.
    assert_eq!(splatmap::float2byte(0.0, Eval::Mono), 0);
}

#[test]
fn read_dump_round_trips_one_record() {
    let mut bytes: Vec<u8> = Vec::new();
    bytes.extend(172i32.to_le_bytes());
    bytes.extend(173i32.to_le_bytes());
    let name = b"Add_To_Alpha";
    bytes.extend((name.len() as i32).to_le_bytes());
    bytes.extend(name);
    for value in [
        1.5f32, 2.5, 3.5, // position
        0.0, 0.0, 0.0, 1.0, // rotation
        1.0, 1.0, 1.0, // lossyScale
        0.0, 0.0, 0.0, // bounds.center
        8.0, 2.0, 11.0, // bounds.size
    ] {
        bytes.extend(value.to_le_bytes());
    }
    let expected = [
        v3(-2.5, 2.5, -2.0),
        v3(5.5, 2.5, -2.0),
        v3(-2.5, 2.5, 9.0),
        v3(5.5, 2.5, 9.0),
    ];
    for point in &expected {
        for value in [point.x, point.y, point.z] {
            bytes.extend(value.to_le_bytes());
        }
    }
    for value in [1i32, 2, 3, 4, 5, 6, 7, 8, 137] {
        bytes.extend(value.to_le_bytes());
    }

    let dir = std::env::temp_dir().join("worldgen-procobj-dump-test");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("procobj-alpha.bin");
    std::fs::write(&path, &bytes).unwrap();

    let objects = read_dump(&path).unwrap();
    assert_eq!(objects.len(), 1);
    let object = &objects[0];
    assert_eq!(object.stage_order, 172);
    assert_eq!(object.order, 173);
    assert_eq!(object.name, "Add_To_Alpha");
    assert_eq!(object.writes, 137);
    assert_eq!(object.cells[3], Cell { x: 7, y: 8 });
    // `Bounds` stores extents, and the dump carries size.
    assert_eq!(object.bounds.extents.z.to_bits(), 5.5f32.to_bits());

    // The identity-rotation, unit-scale case is where `OBB.GetPoint` is exactly
    // `position + bounds.center ± extents`, so the port and the dumped answers must agree bit for
    // bit — which is what makes a disagreement on a real record a statement about the transform.
    let ours = face_points(object);
    for (mine, theirs) in ours.iter().zip(&expected) {
        assert_eq!(
            [mine.x.to_bits(), mine.y.to_bits(), mine.z.to_bits()],
            [theirs.x.to_bits(), theirs.y.to_bits(), theirs.z.to_bits()]
        );
    }
    assert!(cross_check(object, &ours, &object.cells).is_empty());

    std::fs::remove_file(&path).unwrap();
}
