//! Exact jump-ahead for [`super::xorshift`].
//!
//! One step is three xor-shifts, so it is a linear map over GF(2)^32 and `n` steps are that map's
//! `n`-th power — 32 column images, built by square-and-multiply. A placer whose draw count per
//! site is fixed uses it to hand each worker the seed its band starts from; the sequence drawn and
//! the seed left behind are the serial ones.

use super::xorshift;

/// `columns[i]` is the image of bit `i`.
#[derive(Clone, Copy)]
pub(crate) struct Jump([u32; 32]);

impl Jump {
    /// The map that advances a seed by `draws` calls to `xorshift`.
    pub(crate) fn by(draws: u64) -> Jump {
        let mut power = Jump(std::array::from_fn(|bit| xorshift(&mut (1u32 << bit))));
        let mut jump = Jump(std::array::from_fn(|bit| 1u32 << bit));
        let mut left = draws;
        while left != 0 {
            if left & 1 == 1 {
                jump = jump.then(&power);
            }
            power = power.then(&power);
            left >>= 1;
        }
        jump
    }

    pub(crate) fn apply(&self, seed: u32) -> u32 {
        let (mut image, mut bits) = (0, seed);
        while bits != 0 {
            image ^= self.0[bits.trailing_zeros() as usize];
            bits &= bits - 1;
        }
        image
    }

    fn then(&self, next: &Jump) -> Jump {
        Jump(self.0.map(|column| next.apply(column)))
    }

    /// The seeds `0, 1, .. count - 1` jumps past `seed`, which is left `count` jumps on.
    pub(crate) fn starts_and_advance(&self, seed: &mut u32, count: usize) -> Vec<u32> {
        (0..count).map(|_| std::mem::replace(seed, self.apply(*seed))).collect()
    }
}
