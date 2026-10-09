//! The evidence that `EulerToQuaternion` is single-precision throughout.
//!
//! Each triple is a `SpawnInfo.rotation` the game wrote to `monument-scores-*.bin`, paired with the
//! f32 radian value that produced it. All three came from y-only `DecorRotate`s, where the two
//! identity multiplies drop out and the quaternion is exactly `(0, sin(r/2), 0, cos(r/2))` — so a
//! disagreement here is a disagreement about one libm call and nothing else.
//!
//! The control is the point: `(x as f64).sin() as f32` is what `Mathf.Sin` does, and it is wrong
//! on four of these six components. Without the control the
//! test would pass against a port that had never been fixed.

use super::euler_to_quaternion;

/// `(radians, recorded y, recorded w)` — orders 17, 15 and 19 of `traces/4500-1337-ue`.
const RECORDED: [(f32, f32, f32); 3] = [
    (-1.4170802, -0.65072596, 0.7593127),
    (-1.5815794, -0.7109089, 0.70328414),
    (1.5802095, 0.710427, 0.70377094),
];

#[test]
fn y_only_euler_matches_the_game() {
    for (radians, y, w) in RECORDED {
        // Load-bearing: LLVM constant-folds `f32::sin` of a literal in *double* precision, so
        // without this the fixture measures the optimiser rather than the libm call, and fails.
        let radians = std::hint::black_box(radians);
        let got = euler_to_quaternion(0.0, radians, 0.0);
        assert_eq!(got.x.to_bits(), 0, "x for {radians:e}");
        assert_eq!(got.z.to_bits(), 0, "z for {radians:e}");
        assert_eq!(got.y.to_bits(), y.to_bits(), "y for {radians:e}: got {}", got.y);
        assert_eq!(got.w.to_bits(), w.to_bits(), "w for {radians:e}: got {}", got.w);
    }
}

#[test]
fn the_double_precision_reading_would_fail() {
    let wrong = RECORDED.iter().filter(|(radians, y, w)| {
        let half = (radians / 2.0) as f64;
        (half.sin() as f32).to_bits() != y.to_bits() || (half.cos() as f32).to_bits() != w.to_bits()
    });
    assert_eq!(wrong.count(), 3, "double-then-narrow now agrees — the fixture no longer discriminates");
}

/// `eulerAngles` for pure yaw, pinned against the game's own output.
///
/// Each row is a spawn quaternion this port computes for a power substation, with the
/// `eulerAngles` the game recorded for it in `traces/4500-1337-connect/prefabs.json` — the value
/// `Serialization.AddPrefab` stored *before* `World.AddPrefab` re-derived the rotation. Bits, not
/// decimals: the whole question is the last one.
const RECORDED_YAW: [(u32, u32, u32); 6] = [
    // (q.y bits, q.w bits, eulerAngles.y bits), spread across the angle range.
    (0x3dc68052, 0x3f7ecb72, 0x4131fcaa), // 11.1241856
    (0x3f57d39d, 0x3f09ad3d, 0x42e5dd35), // 114.932045
    (0xbf7fe238, 0x3cf6efdc, 0x43377469), // 183.454727
    (0x3f6601fc, 0xbee0c9c5, 0x436815d0), // 232.0852
    (0xbeaf0981, 0x3f70934b, 0x43a0025a), // 320.018372
    (0xbd1c2690, 0x3f7fd05d, 0x43b1d0b1), // 355.6304
];

#[test]
fn euler_angles_matches_the_recorded_output() {
    for (y, w, expected) in RECORDED_YAW {
        let q = super::quat(0.0, f32::from_bits(y), 0.0, f32::from_bits(w));
        let euler = q.euler_angles();
        assert_eq!(euler.x, 0.0);
        assert_eq!(euler.z, 0.0);
        assert_eq!(
            euler.y.to_bits(),
            expected,
            "yaw {:?} -> {}, expected {}",
            (f32::from_bits(y), f32::from_bits(w)),
            euler.y,
            f32::from_bits(expected)
        );
    }
}

/// The two spellings that are the same number and not the same float. `1 - 2y²` misses recorded
/// output the difference of squares matches, so the wrong one has to stay wrong here or the test
/// stops discriminating.
#[test]
fn the_difference_of_squares_is_not_one_minus_two_y_squared() {
    let mut differ = 0;
    for (y, w, _) in RECORDED_YAW {
        let (y, w) = (f32::from_bits(y), f32::from_bits(w));
        let squares = w * w - y * y;
        let one_minus = 1.0f32 - 2.0f32 * y * y;
        if squares.to_bits() != one_minus.to_bits() {
            differ += 1;
        }
    }
    assert!(differ > 0, "the fixture no longer separates the two denominators");
}

/// The extractor is the ZXY arm of `QuaternionScripting::ToEuler`, so a rotation with a nonzero x
/// or z is answered rather than refused.
#[test]
fn a_non_yaw_rotation_is_answered_not_refused() {
    let tilted = super::quat(0.1, 0.5, 0.05, 0.86).euler_angles();
    assert!(tilted.x != 0.0 && tilted.z != 0.0, "a tilted rotation has pitch and roll: {tilted:?}");

    // Pure yaw still leaves the other two components at exactly zero.
    let yaw = super::quat(0.0, 0.5, 0.0, 0.86).euler_angles();
    assert_eq!(yaw.x, 0.0);
    assert_eq!(yaw.z, 0.0);
}

/// `asinf` is a transcription of one specific CRT body, not "an asin". Both of the obvious
/// substitutes are *different functions*, and the test says so with arguments that separate them —
/// otherwise a later reader deletes 40 lines for a one-line `x.asin()`.
#[test]
fn asinf_is_neither_of_the_two_obvious_substitutes() {
    let f64_arm = |x: f32| (x as f64).asin() as f32;
    let ucrt = f32::asin;
    let mut off_f64 = 0;
    let mut off_ucrt = 0;
    // A deterministic sweep of [-1, 1]; no RNG, so a failure names the same argument every time.
    for step in 0..200_001u32 {
        let x = step as f32 / 100_000.0 - 1.0;
        let ours = super::asinf(x);
        if ours.to_bits() != f64_arm(x).to_bits() {
            off_f64 += 1;
        }
        if ours.to_bits() != ucrt(x).to_bits() {
            off_ucrt += 1;
        }
        // Never more than one ulp from the correctly-rounded value, or this is not asin at all.
        let ulps = ours.to_bits() as i64 - f64_arm(x).to_bits() as i64;
        assert!(ulps.abs() <= 1, "asinf({x}) is {ulps} ulp from the f64 arm");
    }
    assert!(off_f64 > 1000, "only {off_f64} arguments separate this from the f64 arm");
    assert!(off_ucrt > 100, "only {off_ucrt} arguments separate this from the UCRT's asinf");
}

/// The three branch boundaries the disassembly turns on, which no accuracy sweep would catch:
/// `2^-14` returns the argument untouched, `0.5` switches to the `head` arm, and `±1` are exact.
#[test]
fn asinf_honours_its_branch_boundaries() {
    let tiny = f32::from_bits(0x0000_0001);
    assert_eq!(super::asinf(tiny).to_bits(), tiny.to_bits(), "below 2^-14 asinf returns x");
    assert_eq!(super::asinf(-0.0).to_bits(), (-0.0f32).to_bits(), "and keeps the sign of a zero");
    assert_eq!(super::asinf(1.0).to_bits(), f32::from_bits(0x3fc9_0fdb).to_bits());
    assert_eq!(super::asinf(-1.0).to_bits(), f32::from_bits(0xbfc9_0fdb).to_bits());
    // Odd about the origin, which the sign-restoring xor gives for free and a mis-transcription
    // of the `head` arm would not.
    for step in 1..=1000u32 {
        let x = step as f32 / 1000.0;
        assert_eq!(super::asinf(-x).to_bits(), (-super::asinf(x)).to_bits(), "asinf(-{x})");
    }
}

/// The singular arm: |z*y - x*w| at or above 0.4999989867 is gimbal lock, where roll is zero and
/// pitch saturates at a quarter turn.
#[test]
fn gimbal_lock_zeroes_the_roll() {
    // x = w = sqrt(1/2), y = z = 0 is a quarter turn about x: z*y - x*w = -0.5.
    let half = (0.5f32).sqrt();
    let euler = super::quat(half, 0.0, 0.0, half).euler_angles();
    assert_eq!(euler.z, 0.0, "roll is zero under gimbal lock: {euler:?}");
    assert!((euler.x - 90.0).abs() < 0.01, "pitch saturates: {euler:?}");
}

/// Both live components are `sinf(pi/4)` = `0x3f3504f3`, so `2 sin²` is not 1 in f32 and the turn
/// is not the exact `(z, 0, -x)` swap: the residual reaches the cells the path stages rasterise.
#[test]
fn rot90_is_the_quaternion_not_the_swap() {
    let q = super::rot90();
    assert_eq!(
        [q.x.to_bits(), q.y.to_bits(), q.z.to_bits(), q.w.to_bits()],
        [0, 0x3f35_04f3, 0, 0x3f35_04f3]
    );
    let turned = q.rotate(crate::unity::v3(0.0, 0.0, 1.0));
    assert!((turned.x - 1.0).abs() < 1e-6 && turned.y == 0.0 && turned.z.abs() < 1e-6, "{turned:?}");
    let v = crate::unity::v3(3000.0, 0.0, 2500.0);
    assert_ne!(q.rotate(v), crate::unity::v3(2500.0, 0.0, -3000.0));
}
