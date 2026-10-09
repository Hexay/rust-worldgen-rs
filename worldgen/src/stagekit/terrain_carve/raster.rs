use crate::terrain::sample::{index, normalize_x, normalize_z};
use crate::terrain::Terrain;
use crate::unity::Vec3;

/// `TerrainMap.ForEachInternal(Vector2i x4)` — two half-plane triangles rasterised with incremental
/// edge functions, unioned rather than intersected, so the quad is filled even when it is concave.
/// See the module head for why this is not [`crate::terrain::sample::for_each_quad`].
pub(crate) fn for_each_quad(
    terrain: &Terrain,
    res: i32,
    corners: [Vec3; 4],
    visit: &mut dyn FnMut(i32, i32),
) {
    let cell = |v: Vec3| {
        (index(normalize_x(terrain, v.x), res), index(normalize_z(terrain, v.z), res))
    };
    let (v0, v1, v2, v3v) = (cell(corners[0]), cell(corners[1]), cell(corners[2]), cell(corners[3]));

    let x_min = v0.0.min(v1.0).min(v2.0).min(v3v.0);
    let x_max = v0.0.max(v1.0).max(v2.0).max(v3v.0);
    let z_min = v0.1.min(v1.1).min(v2.1).min(v3v.1);
    let z_max = v0.1.max(v1.1).max(v2.1).max(v3v.1);

    let (d3, d4) = (v0.1 - v1.1, v1.0 - v0.0);
    let (d5, d6) = (v1.1 - v2.1, v2.0 - v1.0);
    let (d7, d8) = (v2.1 - v0.1, v0.0 - v2.0);
    let (d9, d10) = (v3v.1 - v2.1, v2.0 - v3v.0);
    let (d11, d12) = (v2.1 - v1.1, v1.0 - v2.0);
    let (d13, d14) = (v1.1 - v3v.1, v3v.0 - v1.0);

    let (px, py) = (x_min, z_min);
    let mut e15 = (v2.0 - v1.0) * (py - v1.1) - (v2.1 - v1.1) * (px - v1.0);
    let mut e16 = (v0.0 - v2.0) * (py - v2.1) - (v0.1 - v2.1) * (px - v2.0);
    let mut e17 = (v1.0 - v0.0) * (py - v0.1) - (v1.1 - v0.1) * (px - v0.0);
    let mut e18 = (v1.0 - v2.0) * (py - v2.1) - (v1.1 - v2.1) * (px - v2.0);
    let mut e19 = (v3v.0 - v1.0) * (py - v1.1) - (v3v.1 - v1.1) * (px - v1.0);
    let mut e20 = (v2.0 - v3v.0) * (py - v3v.1) - (v2.1 - v3v.1) * (px - v3v.0);

    let mut z = z_min;
    while z <= z_max {
        let (mut a, mut b, mut c) = (e15, e16, e17);
        let (mut d, mut e, mut f) = (e18, e19, e20);
        let mut x = x_min;
        while x <= x_max {
            if (a | b | c) >= 0 || (d | e | f) >= 0 {
                visit(x, z);
            }
            a += d5;
            b += d7;
            c += d3;
            d += d11;
            e += d13;
            f += d9;
            x += 1;
        }
        e15 += d6;
        e16 += d8;
        e17 += d4;
        e18 += d12;
        e19 += d14;
        e20 += d10;
        z += 1;
    }
}
