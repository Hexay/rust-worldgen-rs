use super::*;

/// Draw order is the thing under test: a permutation still produces a plausible-looking angle, so
/// only values the game recorded catch it. Seed 12345 from `traces/25675327-1000-12345/terrain.json`,
/// seed 1337 from the module docstring's 4500 run.
#[test]
fn axis_angles_match_the_traces() {
    assert_eq!(axis_angles(12345), (180.0, 292.0));
    assert_eq!(axis_angles(1337).1, 51.0);
}

const SEEDS: [u32; 6] = [0, 1, 1337, 12345, 0x8000_0000, u32::MAX];

#[test]
fn a_jump_by_n_is_n_sequential_steps() {
    for draws in [0u64, 1, 2, 3, 4, 31, 32, 33, 1000, 18_000, (1 << 20) + 7] {
        let jump = jump::Jump::by(draws);
        for seed in SEEDS {
            let mut stepped = seed;
            for _ in 0..draws {
                xorshift(&mut stepped);
            }
            assert_eq!(jump.apply(seed), stepped, "{draws} draws from {seed}");
        }
    }
}

/// The period is 2^32 - 1, so a jump by it is the identity on every seed and one past it is one step.
#[test]
fn a_jump_wraps_at_the_period() {
    let (period, one_past) = (jump::Jump::by((1 << 32) - 1), jump::Jump::by(1 << 32));
    for seed in SEEDS {
        assert_eq!(period.apply(seed), seed);
        assert_eq!(one_past.apply(seed), xorshift(&mut { seed }));
    }
}

/// What the placers do with it: bands drawn from jumped seeds, in any order, are the serial stream.
#[test]
fn a_banded_draw_is_the_serial_draw() {
    const BAND: usize = 37;
    for seed in SEEDS {
        for bands in [0usize, 1, 2, 9] {
            let mut serial_seed = seed;
            let serial: Vec<f32> =
                (0..bands * BAND).map(|_| range_f32(&mut serial_seed, -5.0, 5.0)).collect();

            let mut banded_seed = seed;
            let starts = jump::Jump::by(BAND as u64).starts_and_advance(&mut banded_seed, bands);
            let mut banded = vec![0.0f32; bands * BAND];
            for (band, start) in starts.iter().enumerate().rev() {
                let mut own = *start;
                for slot in &mut banded[band * BAND..(band + 1) * BAND] {
                    *slot = range_f32(&mut own, -5.0, 5.0);
                }
            }
            assert_eq!(banded.iter().map(|v| v.to_bits()).collect::<Vec<_>>(), serial.iter().map(|v| v.to_bits()).collect::<Vec<_>>());
            assert_eq!(banded_seed, serial_seed, "the seed left behind, {bands} bands from {seed}");
        }
    }
}

#[test]
fn xorshift_is_the_13_17_5_triple() {
    let mut seed = 1;
    assert_eq!(xorshift(&mut seed), 270369);
}
