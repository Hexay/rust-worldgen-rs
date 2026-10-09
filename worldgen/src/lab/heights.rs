//! Scoring `TerrainHeightMap.GetHeight` against the game's own answers.
//!
//! The probe writes them with `MAPX_HEIGHT_TRACE=<count>`; this is `normals` for the other sampler
//! on the river walk. It exists because neither `paths.json` nor `normals.bin` carries a raw height
//! sample — see docs/guides/BIT-EXACT-METHOD.md on validating an oracle before trusting it.

use std::fs;
use std::path::Path;

use worldgen::formats::le;
use worldgen::oracle::bits::Same;
use worldgen::terrain::sample::Sampler;
use worldgen::math::ulp;
use worldgen::unity::{v3, Vec3};

pub fn read_pairs(path: &Path) -> Result<Vec<(Vec3, f32)>, String> {
    let bytes = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let floats: Vec<f32> = le::values(&bytes, f32::from_le_bytes).collect();
    Ok(floats.as_chunks::<4>().0.iter().map(|&[x, y, z, height]| (v3(x, y, z), height)).collect())
}

/// Exactness, the error's shape, and which step the misses point at.
///
/// The decade histogram comes first deliberately: one ulp of a height near 40 is ~4e-6, so a
/// population decades above that is structural and no rounding choice will close it.
pub fn score(sampler: &Sampler, pairs: &[(Vec3, f32)]) -> usize {
    let (mut exact, mut worst) = (0usize, 0.0f32);
    let mut worst_at = Vec3::default();
    let mut decades = [0usize; 12];
    for (position, want) in pairs {
        let ours = sampler.get_height(*position);
        if ours.same(*want) {
            exact += 1;
            continue;
        }
        let delta = (ours - *want).abs();
        decades[(-delta.log10()).ceil().clamp(0.0, 11.0) as usize] += 1;
        if delta > worst {
            worst = delta;
            worst_at = *position;
        }
    }

    let share = exact as f64 * 100.0 / pairs.len().max(1) as f64;
    println!(
        "  GetHeight {exact} / {} ({share:.3}%)  worst |d| {worst:.3e} at ({}, {})",
        pairs.len(),
        worst_at.x,
        worst_at.z
    );
    for (decade, count) in decades.iter().enumerate() {
        if *count > 0 {
            println!("    |d| <= 1e-{decade:<2} {count:>8}");
        }
    }
    // Absolute error says nothing at this scale; the signed ulp gap does. All misses at +-1 ulp is
    // a final-rounding difference (an FMA contraction, say), not a wrong input.
    let mut gaps: std::collections::BTreeMap<i64, usize> = std::collections::BTreeMap::new();
    for (position, want) in pairs {
        let ours = sampler.get_height(*position);
        if ours != *want {
            let gap = ulp::gap(ours, *want);
            let bucket = 64 - (gap.unsigned_abs()).leading_zeros() as i64;
            *gaps.entry(gap.signum() * bucket).or_default() += 1;
        }
    }
    println!("  signed ulp gap on misses, by magnitude (2^n):");
    for (bucket, count) in &gaps {
        let sign = if *bucket < 0 { "-" } else { "+" };
        println!("    {sign}2^{:<3} {count:>8}", bucket.abs() - 1);
    }

    candidates(sampler, pairs);
    blame(sampler, pairs);
    pairs.len() - exact
}

/// Which spelling of the bilinear blend the game compiled.
///
/// The misses are all sub-quantum, so the cells and weights are right and only the arithmetic is
/// in question. `Mathf` widening is a per-statement choice — the C# stores `num12` to a float local
/// before the outer blend uses it — so the mixed forms are the interesting ones, not just all-f32
/// against all-f64.
type Blend = fn([f32; 4], f32, f32) -> f32;
type Outer = fn(f32, f32, f32) -> f32;

pub fn candidates(sampler: &Sampler, pairs: &[(Vec3, f32)]) {
    let base = sampler.terrain.position.y;
    let scale = sampler.terrain.extent.y;

    let blends: [(&str, Blend); 6] = [
        // Mono evaluates an expression wide but stores a local narrow, and `num12` is the only
        // local here — the upper row is a subexpression of the return and never rounds.
        ("num12 narrowed only", |h, tx, tz| {
            let (txw, tzw) = (tx as f64, tz as f64);
            let (h00, h10, h01, h11) = (h[0] as f64, h[1] as f64, h[2] as f64, h[3] as f64);
            let lower = ((h10 - h00) * txw + h00) as f32 as f64;
            (((h11 - h01) * txw + h01 - lower) * tzw + lower) as f32
        }),
        ("all f64", |h, tx, tz| {
            let (tx, tz) = (tx as f64, tz as f64);
            let (h00, h10, h01, h11) = (h[0] as f64, h[1] as f64, h[2] as f64, h[3] as f64);
            let lower = (h10 - h00) * tx + h00;
            (((h11 - h01) * tx + h01 - lower) * tz + lower) as f32
        }),
        ("all f32", |h, tx, tz| {
            let lower = (h[1] - h[0]) * tx + h[0];
            ((h[3] - h[2]) * tx + h[2] - lower) * tz + lower
        }),
        ("f64, narrow at num12", |h, tx, tz| {
            let (txw, tzw) = (tx as f64, tz as f64);
            let lower = (((h[1] as f64 - h[0] as f64) * txw) + h[0] as f64) as f32;
            let upper = (((h[3] as f64 - h[2] as f64) * txw) + h[2] as f64) as f32;
            ((upper as f64 - lower as f64) * tzw + lower as f64) as f32
        }),
        ("f32 rows, f64 column", |h, tx, tz| {
            let lower = (h[1] - h[0]) * tx + h[0];
            let upper = (h[3] - h[2]) * tx + h[2];
            ((upper as f64 - lower as f64) * tz as f64 + lower as f64) as f32
        }),
        ("f64 rows, f32 column", |h, tx, tz| {
            let (txw,) = (tx as f64,);
            let lower = ((h[1] as f64 - h[0] as f64) * txw + h[0] as f64) as f32;
            let upper = ((h[3] as f64 - h[2] as f64) * txw + h[2] as f64) as f32;
            (upper - lower) * tz + lower
        }),
    ];
    let outers: [(&str, Outer); 2] = [
        ("f64", |base, h, scale| (base as f64 + h as f64 * scale as f64) as f32),
        ("f32", |base, h, scale| base + h * scale),
    ];

    println!("  blend spellings against {} pairs:", pairs.len());
    for (blend_name, blend) in blends {
        for (outer_name, outer) in outers {
            let exact = pairs
                .iter()
                .filter(|(position, want)| {
                    let (h, tx, tz) = sampler.height01_parts(*position);
                    outer(base, blend(h, tx, tz), scale).same(*want)
                })
                .count();
            let share = exact as f64 * 100.0 / pairs.len().max(1) as f64;
            println!("    {blend_name:<22} outer {outer_name}  {exact:>8} ({share:7.3}%)");
        }
    }
}

/// How many misses a few ulps on the cell coordinates would turn into exact matches. A row near
/// 100% names the step outright, as it did for `acos` and then `NormalizeX`.
fn blame(sampler: &Sampler, pairs: &[(Vec3, f32)]) {
    const REACH: i32 = 2;
    let (mut explained, mut sampled) = (0usize, 0usize);
    for (position, want) in pairs {
        if sampler.get_height(*position).same(*want) {
            continue;
        }
        sampled += 1;
        if sampled > 20_000 {
            break;
        }
        let hit = (-REACH..=REACH).any(|dfx| {
            (-REACH..=REACH).any(|dfz| {
                (dfx, dfz) != (0, 0) && sampler.get_height_probed(*position, dfx, dfz).same(*want)
            })
        });
        explained += hit as usize;
    }
    if sampled > 0 {
        let share = explained as f64 * 100.0 / sampled as f64;
        println!("  {explained} / {sampled} misses ({share:.2}%) fixed by <={REACH} ulp on uv");
    }
}
