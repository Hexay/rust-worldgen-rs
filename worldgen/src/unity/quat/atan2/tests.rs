use super::atan2f;
use crate::unity::quat::Quat;

/// 3500/2024's `PlaceCliffsUniform` record 10557: the game's roll is 3.543688, the correctly rounded
/// `atan2` gives 3.5436883. The exact quotient sits 0.0003 ulp from the f32 midpoint, inside the
/// kernel's error; the control pins the `f64` spelling as distinguishable.
#[test]
fn the_table_kernel_rounds_where_the_game_does() {
    let (y, x) = (f32::from_bits(0x3d64_e6a8), f32::from_bits(0x3f67_03e5));
    assert_eq!((y, x), (0.055_884_033, 0.902_403_2));
    assert_eq!(atan2f(y, x), 0.061_849_024);
    assert_eq!((y as f64).atan2(x as f64) as f32, 0.061_849_028);

    let q = Quat {
        x: f32::from_bits(0x3e07_620a),
        y: f32::from_bits(0x3f59_b662),
        z: f32::from_bits(0xbe35_3815),
        w: f32::from_bits(0x3ef4_73d3),
    };
    let e = q.euler_angles();
    assert_eq!((e.x, e.y, e.z), (25.293_396, 122.174_68, 3.543_688));
}

/// Away from rounding midpoints the kernel is the correctly rounded value, in every quadrant.
#[test]
fn the_kernel_agrees_with_f64_almost_everywhere() {
    let mut state = 0x2545_f491_4f6c_dd1du64;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        ((state >> 40) as f32 / (1u64 << 24) as f32) * 2.0 - 1.0
    };
    let mut differ = 0;
    for _ in 0..100_000 {
        let (y, x) = (next(), next());
        let ours = atan2f(y, x);
        let wide = (y as f64).atan2(x as f64) as f32;
        if ours != wide {
            differ += 1;
            assert!((ours.to_bits() as i64 - wide.to_bits() as i64).abs() == 1, "{y} {x}");
        }
    }
    assert!(differ < 10, "{differ} of 100000 differ");
}
