//! The observed range of a float expression, for settling a transcription question with data
//! instead of an argument.
//!
//! The recurring question this answers: a C# `(int)someFloat` compiles under Burst to `cvttss2si`,
//! which returns `int.MinValue` for NaN and for anything outside `i32`, while Rust's `as i32`
//! saturates and maps NaN to `0`. The two agree only while the argument stays in range — which is a
//! fact about the *data*, not about either language. Wrap the expression, run a real map, read the
//! extremes back. [`mathx::float2int`](crate::math::mathx::float2int) is the cast itself.
//!
//! Kept out of the hot kernels deliberately: callers scan on a pass of their own, enabled by a
//! flag, so a `Domain` never costs the bit-exact path anything.

/// Below this, `cvttss2si` cannot represent the truncation. `-2^31` is exactly representable in
/// `f32` and the next value down is `-2^31 - 256`, so the bound is inclusive with nothing between.
const I32_FLOOR: f32 = -2147483648.0;
/// `2^31`, the first `f32` whose truncation does not fit. Exclusive.
const I32_CEILING: f32 = 2147483648.0;

/// True when `(int)value` is the CPU's "integer indefinite" rather than a truncation — NaN, or
/// outside `i32`. This is exactly the set on which `as i32` and `cvttss2si` can disagree.
pub(crate) fn undefined_as_i32(value: f32) -> bool {
    !(value >= I32_FLOOR && value < I32_CEILING)
}

#[derive(Clone, Copy, Debug)]
pub struct Domain {
    pub(crate) name: &'static str,
    pub(crate) min: f32,
    pub(crate) max: f32,
    /// Samples that were NaN. Counted apart from [`Domain::outside`] because the two casts happen
    /// to agree on NaN once the result is clamped to a valid index, and only `outside` does not.
    pub(crate) nan: u64,
    /// Samples outside `i32` — where `as i32` saturates and `cvttss2si` returns `i32::MIN`.
    pub(crate) outside: u64,
    pub(crate) count: u64,
}

impl Domain {
    pub(crate) fn new(name: &'static str) -> Domain {
        Domain { name, min: f32::INFINITY, max: f32::NEG_INFINITY, nan: 0, outside: 0, count: 0 }
    }

    pub(crate) fn observe(&mut self, value: f32) {
        self.count += 1;
        if value < self.min {
            self.min = value;
        }
        if value > self.max {
            self.max = value;
        }
        if value.is_nan() {
            self.nan += 1;
        } else if undefined_as_i32(value) {
            self.outside += 1;
        }
    }

    #[cfg(test)]
    pub(crate) fn merge(&mut self, other: &Domain) {
        self.min = self.min.min(other.min);
        self.max = self.max.max(other.max);
        self.nan += other.nan;
        self.outside += other.outside;
        self.count += other.count;
    }

    /// Whether `as i32` and `cvttss2si` produced the same answer on every sample seen.
    pub(crate) fn casts_agree(&self) -> bool {
        self.outside == 0
    }
}

/// One row per expression, with the verdict spelled out — the point of running this is the last
/// column, not the numbers.
pub fn table(domains: &[Domain]) -> String {
    let mut out = format!(
        "\n  {:<22} {:>14} {:>14} {:>8} {:>12} {:>16}  cast\n",
        "expression", "min", "max", "NaN", "outside i32", "samples"
    );
    for row in domains {
        out.push_str(&format!(
            "  {:<22} {:>14.4} {:>14.4} {:>8} {:>12} {:>16}  {}\n",
            row.name,
            row.min,
            row.max,
            row.nan,
            row.outside,
            row.count,
            if row.casts_agree() { "agrees" } else { "DIVERGES" },
        ));
    }
    out
}

#[cfg(test)]
mod tests;
