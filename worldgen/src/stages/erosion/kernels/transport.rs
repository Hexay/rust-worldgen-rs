//! `TransportSedimentJob` and the diagnostic scans of the arguments it casts.

use crate::runtime::domain::Domain;
use crate::math::mathx;

use super::super::DT;

/// `TransportSedimentJob`. Walked one row segment at a time rather than cell by cell: `index % res`
/// with a runtime `res` is a real 64-bit division per cell, and the vector path needs the row
/// position anyway.
pub(in super::super) fn transport_sediment(
    base: usize,
    sediment_part: &mut [f32],
    source: &[f32],
    velocity: &[[f32; 2]],
    res: usize,
) {
    let mut x = base % res;
    let mut z = base / res;
    let mut local = 0;

    while local < sediment_part.len() {
        let run = (res - x).min(sediment_part.len() - local);
        let mut vectorised = 0..0;

        #[cfg(target_arch = "x86_64")]
        if super::super::simd_available() {
            // SAFETY: AVX2 via `simd_available`; `velocity[base + local..]` covers the run as `velocity` is the
            // whole `res * res` map, and `transport_run` clamps its gather to `[0, res)²`, inside `source` (same size).
            vectorised = unsafe {
                super::super::simd::transport_run(
                    &mut sediment_part[local..local + run],
                    source,
                    &velocity[base + local..],
                    x,
                    z,
                    res,
                )
            };
        }

        for step in (0..vectorised.start).chain(vectorised.end..run) {
            let v = velocity[base + local + step];
            let sx = clamp_index(mathx::float2int((x + step) as f32 - DT * v[0]), res);
            let sz = clamp_index(mathx::float2int(z as f32 - DT * v[1]), res);
            sediment_part[local + step] = source[sz * res + sx];
        }

        local += run;
        x += run;
        if x == res {
            x = 0;
            z += 1;
        }
    }
}

/// `math.clamp(int, 0, Res - 1)`. Integer min/max, so unlike the float clamps the operand order
/// carries nothing.
fn clamp_index(value: i32, res: usize) -> usize {
    value.clamp(0, res as i32 - 1) as usize
}

/// The arguments `transport_sediment` casts to `i32`, and the row hop they carry, scanned over the
/// whole grid so both questions are settled by the data. Diagnostic only — the sim never calls
/// this, and it must keep spelling the expressions the way the kernel above does.
///
/// `sx`/`sz` answer the cast question: `as i32` and `cvttss2si` agree only while the argument stays
/// inside `i32`. `dx`/`dz` answer a different one. `transport` is the only pass whose read radius is
/// not a literal in the source — it is `DT * velocity`, so the data decides it — and that radius is
/// what any blocking scheme has to halo around. See docs/perf/PERF-EROSION.md §13.
///
/// `hops` buckets `|dz|` by row distance, because the extremes alone cannot say whether a long hop
/// is one pathological cell or the common case. Bucket `k` counts `2^(k-1) <= |dz| < 2^k`, with
/// bucket 0 for `|dz| < 1` and the last bucket open-ended.
pub(in super::super) fn transport_domain(
    domains: &mut [Domain; 4],
    hops: &mut [u64; HOPS],
    velocity: &[[f32; 2]],
    res: usize,
) {
    let [sx, sz, dx, dz] = domains;
    for (row, cells) in velocity.chunks(res).enumerate() {
        let z = row as f32;
        for (x, v) in cells.iter().enumerate() {
            sx.observe(x as f32 - DT * v[0]);
            sz.observe(z - DT * v[1]);
            dx.observe(DT * v[0]);
            dz.observe(DT * v[1]);
            hops[hop_bucket(DT * v[1])] += 1;
        }
    }
}

/// Buckets up to `|dz| >= 64`, which is already far past anything a cache-resident tile could halo.
pub(in super::super) const HOPS: usize = 8;

/// The largest row hop inside each band of `rows` rows — the quiet-band screen of
/// docs/perf/PERF-EROSION.md §16.
///
/// §13 killed temporal blocking on the map as a whole, because the halo has to cover a 96-row tail.
/// This asks the weaker question the tail leaves open: whether *some* bands stay quiet long enough
/// to block while the rest run unblocked. One value per band per iteration, appended in band order.
///
/// Band interior only, which makes it a LOWER bound on what a real halo would have to cover — the
/// halo rows have velocities of their own, and a block would have to hold for those too. A band that
/// fails here cannot pass once they are included, so a negative result from this is conclusive and a
/// positive one is not.
pub(in super::super) fn band_hops(into: &mut Vec<f32>, rows: usize, velocity: &[[f32; 2]], res: usize) {
    for band in velocity.chunks(rows * res) {
        let mut worst = 0f32;
        for v in band {
            worst = worst.max((DT * v[1]).abs());
        }
        into.push(worst);
    }
}

fn hop_bucket(dz: f32) -> usize {
    let rows = dz.abs();
    if rows < 1.0 {
        return 0;
    }
    // `log2` of a finite value >= 1 is in `[0, 128]`, so the cast cannot be the indefinite one.
    (rows.log2() as usize + 1).min(HOPS - 1)
}
