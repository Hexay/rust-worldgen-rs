use crate::terrain::Terrain;
use crate::unity::Vec3;

use super::{index, normalize_x, normalize_z};

/// `TerrainMap.ForEach(Vector3 v0, v1, v2, v3, action)` — the two-triangle edge-function
/// rasteriser, in integer cell coordinates. Both triangles test `(e0 | e1 | e2) >= 0` (the C#'s own
/// trick for "all three non-negative"), so it is **winding-sensitive**: a quad handed its corners
/// in the wrong order rasterises nothing at all, silently. `river::topology`'s
/// `quad_visits_each_cell_once` pins that.
///
/// A cell inside both triangles is visited once, which is what makes non-idempotent splat writes
/// order-defined. The four corners are clamped by `index`, so the bounding box is always inside the
/// map and the public overload's `int.MinValue`/`MaxValue` clip does nothing.
pub(crate) fn for_each_quad(
    terrain: &Terrain,
    res: i32,
    p0: Vec3,
    p1: Vec3,
    p2: Vec3,
    p3: Vec3,
    mut action: impl FnMut(i32, i32),
) {
    let cell = |p: Vec3| (index(normalize_x(terrain, p.x), res), index(normalize_z(terrain, p.z), res));
    let (v0, v1, v2, v3) = (cell(p0), cell(p1), cell(p2), cell(p3));

    let x_min = v0.0.min(v1.0).min(v2.0).min(v3.0);
    let x_max = v0.0.max(v1.0).max(v2.0).max(v3.0);
    let y_min = v0.1.min(v1.1).min(v2.1).min(v3.1);
    let y_max = v0.1.max(v1.1).max(v2.1).max(v3.1);

    let (a3, a4) = (v0.1 - v1.1, v1.0 - v0.0);
    let (a5, a6) = (v1.1 - v2.1, v2.0 - v1.0);
    let (a7, a8) = (v2.1 - v0.1, v0.0 - v2.0);
    let (a9, a10) = (v3.1 - v2.1, v2.0 - v3.0);
    let (a11, a12) = (v2.1 - v1.1, v1.0 - v2.0);
    let (a13, a14) = (v1.1 - v3.1, v3.0 - v1.0);

    let edge = |a: (i32, i32), b: (i32, i32), x: i32, y: i32| {
        (a.0 - b.0) * (y - b.1) - (a.1 - b.1) * (x - b.0)
    };
    let mut row = [
        edge(v2, v1, x_min, y_min),
        edge(v0, v2, x_min, y_min),
        edge(v1, v0, x_min, y_min),
        edge(v1, v2, x_min, y_min),
        edge(v3, v1, x_min, y_min),
        edge(v2, v3, x_min, y_min),
    ];

    for y in y_min..=y_max {
        let mut w = row;
        for x in x_min..=x_max {
            if (w[0] | w[1] | w[2]) >= 0 || (w[3] | w[4] | w[5]) >= 0 {
                action(x, y);
            }
            w[0] += a5;
            w[1] += a7;
            w[2] += a3;
            w[3] += a11;
            w[4] += a13;
            w[5] += a9;
        }
        row[0] += a6;
        row[1] += a8;
        row[2] += a4;
        row[3] += a12;
        row[4] += a14;
        row[5] += a10;
    }
}

/// `TerrainMap.ForEach(Vector3 v0, v1, v2, action)` — the single-triangle overload of
/// [`for_each_quad`], and winding-sensitive for the same reason: the test is `(e0 | e1 | e2) >= 0`,
/// so a triangle handed clockwise rasterises nothing. `TerrainFootprint.ForEachTriangle` is the
/// caller that reorders for it.
pub(crate) fn for_each_triangle(
    terrain: &Terrain,
    res: i32,
    p0: Vec3,
    p1: Vec3,
    p2: Vec3,
    mut action: impl FnMut(i32, i32),
) {
    let cell = |p: Vec3| (index(normalize_x(terrain, p.x), res), index(normalize_z(terrain, p.z), res));
    let (v0, v1, v2) = (cell(p0), cell(p1), cell(p2));

    let x_min = v0.0.min(v1.0).min(v2.0);
    let x_max = v0.0.max(v1.0).max(v2.0);
    let y_min = v0.1.min(v1.1).min(v2.1);
    let y_max = v0.1.max(v1.1).max(v2.1);

    let (a3, a4) = (v0.1 - v1.1, v1.0 - v0.0);
    let (a5, a6) = (v1.1 - v2.1, v2.0 - v1.0);
    let (a7, a8) = (v2.1 - v0.1, v0.0 - v2.0);

    let edge = |a: (i32, i32), b: (i32, i32), x: i32, y: i32| {
        (a.0 - b.0) * (y - b.1) - (a.1 - b.1) * (x - b.0)
    };
    let mut row = [
        edge(v2, v1, x_min, y_min),
        edge(v0, v2, x_min, y_min),
        edge(v1, v0, x_min, y_min),
    ];

    for y in y_min..=y_max {
        let mut w = row;
        for x in x_min..=x_max {
            if (w[0] | w[1] | w[2]) >= 0 {
                action(x, y);
            }
            w[0] += a5;
            w[1] += a7;
            w[2] += a3;
        }
        row[0] += a6;
        row[1] += a8;
        row[2] += a4;
    }
}
