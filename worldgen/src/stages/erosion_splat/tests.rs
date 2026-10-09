use super::*;

// The Float2Byte/Byte2Float codec tests live in `crate::terrain::splatmap`, which owns both spellings.

use crate::terrain::splatmap::float2byte;

/// This stage writes through `Eval::Burst` because `PaintSplatJob` is `[BurstCompile]`. If someone
/// switches it to the Mono spelling the stage goes non-exact at size 4500 by 11 bytes — small
/// enough to look like noise, so pin the choice here rather than relying on the fixture to catch it.
fn burst(value: f32) -> u8 {
    float2byte(value, crate::terrain::splatmap::Eval::Burst)
}

/// The rescale keeps the cell summing to 255-ish rather than letting the target channel grow the
/// total — that is the whole point of `AddSplat`, and getting it wrong is invisible in one channel.
#[test]
fn add_splat_renormalises_the_other_channels() {
    let res = 1;
    let mut splat = vec![0u8; SPLAT_CHANNELS];
    splat[DIRT] = 255;
    add_splat(&mut splat, res, 0, 0, STONES, 0.5);

    assert_eq!(splat[STONES], burst(0.5));
    let total: i32 = splat.iter().map(|b| *b as i32).sum();
    assert!((total - 255).abs() <= 2, "channels sum to {total}");
}

/// A channel already saturated is left alone entirely — no rescale, no write.
#[test]
fn add_splat_skips_a_full_channel() {
    let mut splat = vec![0u8; SPLAT_CHANNELS];
    splat[STONES] = 255;
    splat[DIRT] = 30;
    let before = splat.clone();
    add_splat(&mut splat, 1, 0, 0, STONES, 0.5);
    assert_eq!(splat, before);
}

/// `Index` truncates toward zero and clamps, so the half-cell-negative `normX` the job builds for
/// column 0 lands on cell 0 rather than wrapping.
#[test]
fn splat_index_clamps_the_half_cell_underflow() {
    let res = 512;
    assert_eq!(splat_index(-0.5 / 1025.0, res), 0);
    assert_eq!(splat_index(1.0, res), res - 1);
    assert_eq!(splat_index(0.5, res), 256);
}

/// Concavity is the neighbour mean minus the centre, clamped at zero; a cell above its neighbours
/// scores zero rather than negative, and the gradient is a central difference.
#[test]
fn concavity_factor_matches_the_job() {
    let res = 3;
    let delta = vec![0.0, 1.0, 0.0, 2.0, 0.0, 4.0, 0.0, 3.0, 0.0];
    let (concavity, gradient) = concavity_factor(&delta, res, 1, 1);
    assert_eq!(concavity, (1.0 + 2.0 + 3.0 + 4.0) / 4.0);
    assert_eq!(gradient, ((4.0f32 - 2.0).powi(2) + (3.0f32 - 1.0f32).powi(2)).sqrt());
}
