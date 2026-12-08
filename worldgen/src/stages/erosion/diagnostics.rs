//! Allocation footprint, per-iteration hashing and the freeze/activity measurements.

use crate::terrain::Terrain;

use super::{Activity, Frozen, Keep, BAND_ROWS, LINE};

pub(super) fn frozen_stats(active: &[(u32, u32)], res: usize, depth: f32) -> Frozen {
    let lines_in = |lo: usize, hi: usize| (hi / LINE).saturating_sub(lo.div_ceil(LINE)) as u64;
    let mut out = Frozen {
        depth,
        total_cells: (res * res) as u64,
        total_lines: (res.div_ceil(LINE) * res) as u64,
        ..Frozen::default()
    };
    for &(lo, hi) in active {
        let (lo, hi) = (lo as usize, hi as usize);
        out.cells += (res - (hi - lo)) as u64;
        out.rows += u64::from(lo >= hi);
        out.lines += lines_in(0, lo) + lines_in(hi, res);
    }
    out
}

/// What [`run`](super::run) allocates, per array, for a terrain of this size.
///
/// Kept beside the allocations in `run` so the two drift visibly rather than silently — and checked
/// against the tracking allocator by `cost --mem`; see [`crate::runtime::mem`].
///
/// The ocean index list is deliberately absent: its length is how much of the map is below sea
/// level, which is a property of the seed and not of the size. It is what the unattributed row is
/// for.
pub fn footprint(terrain: &Terrain, keep: Keep) -> Vec<crate::runtime::mem::Alloc> {
    let len = terrain.height_len();
    let f32s = |n: usize| n * len * std::mem::size_of::<f32>();
    let mut allocs = vec![
        crate::runtime::mem::Alloc {
            name: "flux",
            bytes: f32s(4),
            // NOT tileable, despite being read by only one pass: `output_flux` starts from
            // `carried = flux[i][k]`, so every cell's four pipes accumulate across all 512
            // iterations. A rolling window would restart them at zero.
            note: "carried across iterations by output_flux; structural",
        },
        crate::runtime::mem::Alloc {
            name: "velocity",
            bytes: f32s(2),
            // Also an accumulator: `adjust_water_by_flux` does `velocity[i] += delta * DT`.
            note: "carried across iterations by adjust water; structural",
        },
        crate::runtime::mem::Alloc { name: "height", bytes: f32s(1), note: "the map being eroded" },
        crate::runtime::mem::Alloc {
            name: "height_dst",
            bytes: f32s(1),
            note: "double buffer; the swap replaces the C#'s copy",
        },
        crate::runtime::mem::Alloc {
            name: "min_height",
            bytes: f32s(1),
            note: "erosion floor, read every iteration",
        },
        crate::runtime::mem::Alloc { name: "water", bytes: f32s(1), note: "live every pass" },
        crate::runtime::mem::Alloc { name: "sediment", bytes: f32s(1), note: "live every pass" },
        crate::runtime::mem::Alloc {
            name: "sediment_copy",
            bytes: f32s(1),
            note: "transport reads the pre-pass values",
        },
        crate::runtime::mem::Alloc {
            name: "quantised",
            bytes: len * std::mem::size_of::<i16>(),
            note: "the returned height map",
        },
    ];
    if keep.angle {
        allocs.push(crate::runtime::mem::Alloc {
            name: "angle",
            bytes: f32s(1),
            note: "GenerateErosionSplat only — fused, the loop needs one row, not the map",
        });
    }
    if keep.delta {
        allocs.push(crate::runtime::mem::Alloc {
            name: "delta",
            bytes: f32s(1),
            note: "GenerateErosionSplat only — Keep::HEIGHT_ONLY drops it",
        });
        allocs.push(crate::runtime::mem::Alloc {
            name: "original",
            bytes: f32s(1),
            note: "pre-erosion copy, exists only to make delta",
        });
    }
    allocs
}

/// `[[f32; N]]` as one flat `[f32]` — the same memory a `NativeArray<float2>` reinterprets.
pub(super) fn flatten<const N: usize>(values: &[[f32; N]]) -> &[f32] {
    // Safe: [f32; N] is repr-transparent over N contiguous f32 with no padding.
    // SAFETY: layout per the line above; same allocation and borrow as `values`, `len * N` floats.
    unsafe { std::slice::from_raw_parts(values.as_ptr() as *const f32, values.len() * N) }
}

/// FNV-1a over the raw float bits, one 32-bit word at a time — the same walk `ErosionTrace.Fnv1a`
/// does, so the two are directly comparable.
pub fn hash_floats(values: &[f32]) -> u64 {
    hash_more(FNV_BASIS, values)
}

pub(super) const FNV_BASIS: u64 = 14695981039346656037;

/// [`hash_floats`] continued from `hash`, so an array can be hashed in pieces.
pub(super) fn hash_more(mut hash: u64, values: &[f32]) -> u64 {
    for value in values {
        hash ^= value.to_bits() as u64;
        hash = hash.wrapping_mul(1099511628211);
    }
    hash
}

/// `height` is the iteration's input and `height_dst` what the sweep wrote, both live between the
/// sweep and `copy_back`. Compared on bits, not value: `-0.0 == 0.0` in float and they are not the
/// same cell state (`fixtures-cannot-record-negative-zero`).
pub(super) fn measure_activity(height: &[f32], height_dst: &[f32], res: usize) -> Activity {
    let mut out = Activity::default();
    let mut band_moved = false;
    for z in 0..res {
        let span = z * res..(z + 1) * res;
        let (before, after) = (&height[span.clone()], &height_dst[span]);
        let same = before
            .iter()
            .zip(after)
            .filter(|(a, b)| a.to_bits() == b.to_bits())
            .count() as u64;
        out.inert_cells += same;
        out.inert_lines += before
            .chunks(LINE)
            .zip(after.chunks(LINE))
            .filter(|(a, b)| a.iter().zip(*b).all(|(x, y)| x.to_bits() == y.to_bits()))
            .count() as u64;
        if same == res as u64 {
            out.inert_rows += 1;
        } else {
            band_moved = true;
        }
        if z % BAND_ROWS == BAND_ROWS - 1 || z == res - 1 {
            out.inert_bands += u64::from(!band_moved);
            band_moved = false;
        }
    }
    out
}
