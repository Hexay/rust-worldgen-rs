//! Bit equality, for scoring a port against the game's answers.
//!
//! `==` on `f32` is the wrong comparison here and silently so: `-0.0 == 0.0` is true, so a scorer
//! written with `==` cannot see a sign-of-zero divergence. Both signs occur in the game's recorded
//! answers (`normals.bin`'s `normal.x`, for one), and the sign
//! survives normalisation into Slerp's cross product, so it is not cosmetic.
//!
//! Use this at every site that decides *exact vs miss*. `==` stays correct for ordering,
//! thresholds, and anywhere the game itself compares floats.

use crate::unity::{Vec2, Vec3};

pub trait Same {
    /// Bit-for-bit equality: distinguishes `-0.0` from `0.0`, and a NaN matches one with the same
    /// payload — which is what a bit-exact port wants, and the other place `==` gets it wrong.
    fn same(self, other: Self) -> bool;
}

impl Same for f32 {
    fn same(self, other: Self) -> bool {
        self.to_bits() == other.to_bits()
    }
}

impl Same for Vec3 {
    fn same(self, other: Self) -> bool {
        self.x.same(other.x) && self.y.same(other.y) && self.z.same(other.z)
    }
}

impl Same for Vec2 {
    fn same(self, other: Self) -> bool {
        self.x.same(other.x) && self.y.same(other.y)
    }
}

#[cfg(test)]
mod tests {
    use super::Same;
    use crate::unity::v3;

    #[test]
    fn zero_signs_are_distinguished() {
        // black_box, or these fold to constants and assert nothing — the same hazard as quat/tests.
        let (zero, neg_zero) = (std::hint::black_box(0.0f32), std::hint::black_box(-0.0f32));
        assert!(zero == neg_zero, "the comparison this module exists to replace");
        assert!(!zero.same(neg_zero));
        assert!(!v3(0.0, 1.0, 0.0).same(v3(-0.0, 1.0, 0.0)));
        assert!(v3(-0.0, 1.0, -0.0).same(v3(-0.0, 1.0, -0.0)));
    }

    /// The second thing `==` gets wrong: a recorded NaN can only ever be scored as a miss under
    /// `==`, however exactly the port reproduced it.
    #[test]
    fn matching_nan_payloads_are_equal() {
        let nan = std::hint::black_box(f32::NAN);
        assert!(nan != nan);
        assert!(nan.same(f32::NAN));
        assert!(!nan.same(f32::from_bits(f32::NAN.to_bits() | 1)));
    }
}
