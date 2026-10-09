//! `PlaceMonuments`' RNG stream as `MonumentTrace` records it.
//!
//! The stage's attempt loop is inline in `Process`, so there is no method to hook per attempt. But
//! every attempt draws exactly three values in a fixed order — `Range` for x, `Range` for z, then
//! `Value` for the filter roll — so `SeedRandom`'s stream *is* the attempt stream. Same move as
//! reading `heights.bin` as the river walk's positions; see docs/guides/BIT-EXACT-METHOD.md section 3b.
//!
//! `Shuffle` draws from the *integer* overload, which the trace deliberately does not hook. So the
//! first record's pre-state is the seed as it stood after the whole prefab list was shuffled — a
//! direct check on the ordering, without the shuffle's own draws cluttering the stream.

use std::fs;
use std::path::Path;

use crate::formats::le;

pub struct Draw {
    pub before: u32,
    pub(crate) after: u32,
    pub(crate) result: f32,
}

pub fn read_draws(path: &Path) -> Result<Vec<Draw>, String> {
    let bytes = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let words: Vec<u32> = le::values(&bytes, u32::from_le_bytes).collect();
    Ok(words
        .as_chunks::<3>()
        .0
        .iter()
        .map(|&[before, after, result]| Draw { before, after, result: f32::from_bits(result) })
        .collect())
}
