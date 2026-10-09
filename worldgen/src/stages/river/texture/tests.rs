use super::*;

/// `TerrainSplat.TypeToIndex(128)` — gravel, which is what every river paints.
const GRAVEL: usize = 7;

/// `BitUtility.Float2Byte` clears the float's low mantissa byte before scaling, so it is not
/// `round(f * 255)`: values a hair under a boundary snap down with it.
#[test]
fn float2byte_clears_the_low_mantissa_byte() {
    assert_eq!(float2byte(0.0), 0);
    assert_eq!(float2byte(1.0), 255);
    assert_eq!(float2byte(0.5), 128);

    // 0.5 with the bottom byte of the mantissa set: the mask throws it away.
    let dirty = f32::from_bits(0.5f32.to_bits() | 0xFF);
    assert_eq!(float2byte(dirty), float2byte(0.5));
}

/// The cast is `conv.u1` — truncating, and wrapping rather than clamping. `SetSplat` divides by
/// `1 - old`, which exceeds one whenever the new weight is lower than the old, so channels really
/// do arrive here above 1.0.
#[test]
fn float2byte_wraps_above_one() {
    assert_eq!(float2byte(1.2), 50);
    assert_ne!(float2byte(1.2), 255);
    // Truncation is toward zero and the low byte is then taken unsigned, so a negative argument
    // does not clamp to 0 either. Nothing in this stage produces one — recorded for the next
    // caller that reuses `Float2Byte`.
    assert_eq!(float2byte(-0.3), 181);
}

/// `Byte2Float` is the multiply by 1/255 rounded to f32, not a division.
#[test]
fn byte2float_round_trips_the_endpoints() {
    assert_eq!(byte2float(0), 0.0);
    assert_eq!(float2byte(byte2float(255)), 255);
    assert_eq!(float2byte(byte2float(128)), 128);
}

/// `SetSplat` sets, it does not add: a zero weight drives the channel to zero and rescales the
/// other seven upward by `1 / (1 - old)`.
#[test]
fn set_splat_rescales_the_other_channels() {
    let res = 1;
    let mut splat = vec![0u8; SPLAT_CHANNELS];
    splat[0] = 128; // dirt at ~0.502
    splat[GRAVEL * res * res] = 0;

    set_splat(&mut splat, res, 0, 0, GRAVEL, 0.5);
    assert_eq!(splat[GRAVEL], float2byte(0.5));
    // scale = (1 - 0.5) / (1 - 0) = 0.5, so dirt halves.
    assert_eq!(splat[0], float2byte((0.5f64 * byte2float(128) as f64) as f32));

    // A cell already saturated in this channel is left alone entirely.
    let mut full = vec![0u8; SPLAT_CHANNELS];
    full[GRAVEL] = 255;
    full[0] = 40;
    let before = full.clone();
    set_splat(&mut full, res, 0, 0, GRAVEL, 0.25);
    assert_eq!(full, before);
}

/// Only a single-bit splat id maps to a channel; `TypeToIndex` would throw on anything else.
#[test]
fn channel_of_accepts_only_single_channels() {
    assert_eq!(channel_of(128).unwrap(), 7);
    assert_eq!(channel_of(1).unwrap(), 0);
    assert!(channel_of(0).is_err());
    assert!(channel_of(129).is_err());
    assert!(channel_of(256).is_err());
}
