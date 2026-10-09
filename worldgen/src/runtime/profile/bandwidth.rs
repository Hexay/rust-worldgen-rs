//! The machine's streaming bandwidth, measured — the denominator for the profile's `of ceil` column.
//!
//! A pass's GB/s means nothing on its own: 45 GB/s is saturated on a dual-channel desktop and idle
//! on a server. Dividing by a rate measured on the same pool, on the same machine, in the same run
//! is what turns the number into a verdict.

use crate::runtime::par::Par;

/// Per array. Three of these must exceed L3 (96 MB on the 7800X3D) or the probe measures cache and
/// reports a ceiling no DRAM-bound pass could ever approach.
const ELEMENTS: usize = 16 << 20;
const REPS: usize = 5;

/// STREAM triad (`a = b + k * c`) over arrays too large for L3, on `par`'s pool so the result is
/// comparable with the pass rates in the same table.
///
/// Reps take the MAXIMUM rate — the minimum time — rather than the mean: contention only ever makes
/// a run slower, so the best sample converges on the uncontended rate while the mean does not. That
/// is the same rule the erosion thread-scaling sweep had to adopt; see docs/perf/PERF-EROSION.md §10.
///
/// GOTCHA: this allocates 192 MB. Peak-memory work must not run it — at size 4500 the stage's
/// 995 MB hides it, but at size 1000 the stage peaks at 64 MB and the probe would BE the peak.
/// That is why it is behind `--bandwidth` and not implied by `--profile`.
pub(crate) fn ceiling(par: Par) -> f64 {
    let b = vec![1.0f32; ELEMENTS];
    let c = vec![2.0f32; ELEMENTS];
    let mut a = vec![0.0f32; ELEMENTS];

    let mut best = 0.0f64;
    for _ in 0..REPS {
        let started = std::time::Instant::now();
        par.map1(&mut a, 1, |base, part| {
            // Sliced, then zipped, so the loop carries three bounds checks instead of two per
            // element. Indexing `b[base + local]` instead measures the ceiling low.
            let b = &b[base..base + part.len()];
            let c = &c[base..base + part.len()];
            for ((out, b), c) in part.iter_mut().zip(b).zip(c) {
                *out = b + 3.0 * c;
            }
        });
        let seconds = started.elapsed().as_secs_f64();
        // Two reads and a write, and the write pulls its line in first unless the compiler emits
        // non-temporal stores — which LLVM does not do here. So three streams, not two.
        let moved = (ELEMENTS * 3 * std::mem::size_of::<f32>()) as f64;
        best = best.max(moved / seconds);
        std::hint::black_box(&a);
    }
    best
}
