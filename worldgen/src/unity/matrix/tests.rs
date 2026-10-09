use super::*;
use crate::unity::quat::quat;

const IDENTITY: Quat = Quat { x: 0.0, y: 0.0, z: 0.0, w: 1.0 };

/// A y-only quaternion is every rotation `PlaceMonuments` ever produces (`DecorRotate` writes zero
/// x and z), so the round trip through `TRS` and back has to be exact there.
#[test]
fn trs_then_inverse_round_trips_a_y_rotation_exactly() {
    let angle: f32 = 0.7;
    let rot = quat(0.0, (angle / 2.0).sin(), 0.0, (angle / 2.0).cos());
    let forward = Matrix4x4::trs(v3(1611.5, 3.25, 1300.4), rot, v3(1.0, 1.0, 1.0));
    let back = forward.inverse();
    for point in [v3(0.0, 0.0, 0.0), v3(64.0, 0.0, -64.0), v3(-2250.0, 12.5, 2250.0)] {
        let there = forward.multiply_point_3x4(point);
        let home = back.multiply_point_3x4(there);
        for (a, b) in [(home.x, point.x), (home.y, point.y), (home.z, point.z)] {
            assert!((a - b).abs() <= 1e-3, "{a} vs {b}");
        }
    }
}

#[test]
fn trs_puts_translation_in_the_last_column_and_scales_the_basis() {
    let m = Matrix4x4::trs(v3(1.0, 2.0, 3.0), IDENTITY, v3(2.0, 4.0, 8.0));
    assert_eq!([m.m[0][3], m.m[1][3], m.m[2][3]], [1.0, 2.0, 3.0]);
    assert_eq!([m.m[0][0], m.m[1][1], m.m[2][2]], [2.0, 4.0, 8.0]);
    assert_eq!(m.m[3], [0.0, 0.0, 0.0, 1.0]);
}

/// `MultiplyPoint3x4` uses the translation column, unlike `MultiplyVector`.
#[test]
fn multiply_point_applies_the_translation() {
    let m = Matrix4x4::trs(v3(10.0, -5.0, 0.5), IDENTITY, v3(1.0, 1.0, 1.0));
    assert_eq!(m.multiply_point_3x4(v3(1.0, 1.0, 1.0)), v3(11.0, -4.0, 1.5));
}

/// How far the f32 Gauss-Jordan strays from an accurate inverse on `mountain_1`'s transform: at
/// most two ulps per entry.
///
/// A bound, not a target. The exact inverse is the *wrong* answer here (see
/// [`Matrix4x4::inverse_wide`]); this says only that the two candidates stay within a couple of
/// ulps of each other.
///
/// Inputs are the captured ones, not `landmarks.json`'s, whose scale and quaternion are an ulp out.
#[test]
fn the_inverse_is_within_two_ulps_of_exact_on_the_order_11_transform() {
    let f = f32::from_bits;
    let rot = quat(f(0), f(1065226450), f(0), f(1039878280));
    let forward =
        Matrix4x4::trs(v3(f(1149721010), f(1102796077), f(3297527938)), rot, v3(1.0, 1.0, 1.0));
    let ours = forward.inverse();

    // The exact inverse of this affine transform, computed in f64 and rounded once.
    let wide = |value: f32| value as f64;
    let basis = |c: usize| [wide(forward.m[0][c]), wide(forward.m[1][c]), wide(forward.m[2][c])];
    let translation = [wide(forward.m[0][3]), wide(forward.m[1][3]), wide(forward.m[2][3])];
    for c in 0..3 {
        let axis = basis(c);
        let sqr = axis[0] * axis[0] + axis[1] * axis[1] + axis[2] * axis[2];
        let row: Vec<f64> = axis.iter().map(|a| a / sqr).collect();
        let last: f64 = -(0..3).map(|i| row[i] * translation[i]).sum::<f64>();
        for (j, exact) in row.iter().chain(std::iter::once(&last)).enumerate() {
            let (got, want) = (ours.m[c][j], *exact as f32);
            // A structural zero — this rotation is y-only, so the off-axis basis entries are
            // exactly zero — can come back as -0.0, where an ulp distance is meaningless.
            if want == 0.0 {
                assert_eq!(got.abs(), 0.0, "row {c} column {j}: {got} against a structural zero");
                continue;
            }
            let gap = crate::math::ulp::distance(got, want);
            assert!(gap <= 2, "row {c} column {j}: {gap} ulps from exact ({got} vs {want})");
        }
    }
}

/// The game's own `localToWorld` and `localToWorld.inverse` for order 11, captured rather than
/// inferred — `traces/mountain-1337-5000-mat/placement-matrices.json`, one record, `mountain_1`.
///
/// Raw IEEE bits on both sides. The decimals in that file are a comment; `"R"` is not something to
/// stake a ulp on, which is why the probe writes `localToWorldBits`/`worldToLocalBits` at all.
///
/// What the capture settles before any port runs:
///
/// - **`worldToLocal` is not the transpose.** The rotation is y-only at scale 1, so the exact
///   inverse of the basis *is* its transpose; the game's differs by 3-4 ulps per entry. The native
///   Gauss-Jordan really does leave that much on the table, so an accurate inverse is the wrong
///   target.
/// - **Two entries are negative zero** (`0x80000000`), where an analytic inverse gives `+0.0`.
///   Sign of zero survives into `MultiplyPoint3x4` only through `-0.0 * x`, so this is a witness to
///   the elimination order rather than something that moves a uv on its own.
#[test]
fn the_captured_order_11_matrices_are_reproduced_bit_for_bit() {
    let f = f32::from_bits;
    let pos = v3(f(1149721010), f(1102796077), f(3297527938));
    let rot = quat(f(0), f(1065226450), f(0), f(1039878280));
    let scale = v3(f(1065353216), f(1065353216), f(1065353216));

    #[rustfmt::skip]
    let forward_truth: [u32; 16] = [
        3212331716, 0, 1048142458, 1149721010,
        0, 1065353216, 0, 1102796077,
        3195626106, 0, 3212331716, 3297527938,
        0, 0, 0, 1065353216,
    ];
    #[rustfmt::skip]
    let inverse_truth: [u32; 16] = [
        3212331719, 2147483648, 3195626110, 1145190556,
        0, 1065353216, 0, 3250279725,
        1048142461, 2147483648, 3212331720, 3299411405,
        0, 0, 0, 1065353216,
    ];

    let forward = Matrix4x4::trs(pos, rot, scale);
    let inverse = forward.inverse();
    let report = |name: &str, got: &Matrix4x4, want: &[u32; 16]| -> Vec<String> {
        (0..16)
            .filter(|i| got.m[i / 4][i % 4].to_bits() != want[*i])
            .map(|i| {
                let (a, b) = (got.m[i / 4][i % 4], f(want[i]));
                format!(
                    "{name} m{}{}: {a} ({:#010x}) want {b} ({:#010x}), {} ulps",
                    i / 4,
                    i % 4,
                    a.to_bits(),
                    want[i],
                    crate::math::ulp::distance(a, b)
                )
            })
            .collect()
    };
    let mut bad = report("localToWorld", &forward, &forward_truth);
    bad.extend(report("worldToLocal", &inverse, &inverse_truth));
    assert!(bad.is_empty(), "{} entries differ:\n  {}", bad.len(), bad.join("\n  "));
}

#[test]
fn a_non_uniform_scale_inverts_per_axis() {
    let m = Matrix4x4::trs(v3(0.0, 0.0, 0.0), IDENTITY, v3(2.0, 4.0, 8.0));
    let back = m.inverse();
    assert_eq!(back.multiply_point_3x4(v3(2.0, 4.0, 8.0)), v3(1.0, 1.0, 1.0));
}
