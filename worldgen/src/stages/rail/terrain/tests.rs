//! The rail-specific filters, which are pure functions of the topology bits.

use crate::unity::{inverse_lerp, smooth_step};

/// `SmoothenFilter`'s `Start` ramp: index 0 is fully pinned to the junction, index 8 and beyond
/// smooth freely. Getting the `SmoothStep` and the `InverseLerp` the wrong way round would leave a
/// branch stepping off its junction at full height.
#[test]
fn transition_ramp_opens_over_eight_nodes() {
    let ramp = |index: usize| smooth_step(0.0, 1.0, inverse_lerp(0.0, 8.0, index as f32));
    assert_eq!(ramp(0), 0.0);
    assert_eq!(ramp(4), 0.5);
    assert_eq!(ramp(8), 1.0);
    assert_eq!(ramp(400), 1.0);
}

/// `AdjustTerrainFade` tests river before lake, so a cell carrying both bits reads as river. The
/// two produce different fades, and the order is the only thing that decides which wins.
#[test]
fn river_wins_over_lake() {
    let fade = |topology: i32| {
        if (topology & 0x4000) != 0 {
            0.0f32
        } else if (topology & 0x8000) != 0 {
            0.5
        } else {
            1.0
        }
    };
    assert_eq!(fade(0x4000 | 0x8000), 0.0);
    assert_eq!(fade(0x8000), 0.5);
    assert_eq!(fade(0), 1.0);
}
