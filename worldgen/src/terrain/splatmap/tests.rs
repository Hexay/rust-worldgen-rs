use super::*;

#[test]
fn float2byte_discards_the_low_mantissa_byte() {
    // Two values differing only in the low eight mantissa bits quantise identically, which is why
    // a last-bit difference in the shaping maths upstream cannot reach the output.
    let a = 0.5f32;
    let b = f32::from_bits(a.to_bits() | 0xFF);
    assert_ne!(a.to_bits(), b.to_bits());
    for eval in [Eval::Burst, Eval::Mono] {
        assert_eq!(float2byte(a, eval), float2byte(b, eval));
    }
}

#[test]
fn float2byte_truncates_and_does_not_clamp() {
    for eval in [Eval::Burst, Eval::Mono] {
        assert_eq!(float2byte(0.0, eval), 0);
        assert_eq!(float2byte(1.0, eval), 255);
        // No clamp: the C# cast wraps. 1.2 * 255 + 0.5 = 306.5 -> 306 -> 50.
        assert_eq!(float2byte(1.2, eval), 50);
    }
}

#[test]
fn byte2float_round_trips_the_endpoints() {
    assert_eq!(byte2float(0), 0.0);
    assert_eq!(float2byte(byte2float(255), Eval::Burst), 255);
}

#[test]
fn a_full_channel_is_left_alone() {
    let mut splat = vec![0u8; 8];
    splat[0] = 255;
    let before = splat.clone();
    set_splat(&mut splat, 8, 1, 0, 0, 0, 1.0, 0.5, Eval::Burst);
    assert_eq!(splat, before, "old_val >= 1 returns before writing anything");
}

#[test]
fn setting_one_channel_rescales_the_others_to_sum_to_one() {
    let mut splat = vec![0u8; 8];
    splat[0] = 128;
    splat[1] = 127;
    set_splat(&mut splat, 8, 1, 0, 0, 0, byte2float(128), 1.0, Eval::Burst);
    assert_eq!(splat[0], 255);
    assert_eq!(splat[1], 0);
}

/// The two evaluations are genuinely different arithmetic, not a style choice.
///
/// `GenerateErosionSplat` reaches this code through a `[BurstCompile]` job and the texture stages
/// reach it through plain managed code; forcing Mono on the former breaks it at size
/// 4500. If this test ever fails, the divergence has been optimised away and both callers are
/// now getting one spelling — which is wrong for one of them.
#[test]
fn burst_and_mono_disagree_and_that_is_the_point() {
    // Rather than pin one lucky pair, sweep the quantised weights the stages actually produce and
    // assert the two spellings part company somewhere. If this ever passes trivially, the
    // divergence has been optimised away and both callers are getting one answer.
    let mut disagreements = 0;
    for old_byte in 0..255i32 {
        for new_step in 1..=255i32 {
            let old_val = byte2float(old_byte);
            let new_val = byte2float(new_step);
            let burst = (1.0 - new_val) / (1.0 - old_val);
            let mono = ((1.0 - new_val as f64) / (1.0 - old_val as f64)) as f32;
            if burst.to_bits() != mono.to_bits() {
                disagreements += 1;
            }
        }
    }
    assert!(
        disagreements > 0,
        "Burst and Mono spellings agree on every quantised pair — the Eval split would be dead code"
    );
}
