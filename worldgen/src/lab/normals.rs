//! Scoring `TerrainHeightMap.GetNormal` against the game's own answers.
//!
//! `GetNormal` bottoms out in `Vector3.Slerp`, which is native (see [`worldgen::unity::slerp`]), so the only
//! way to know which implementation Unity compiled is to compare against recorded pairs. The probe
//! writes them with `MAPX_NORMAL_TRACE=<count>`.

use std::fs;
use std::path::Path;

use worldgen::formats::le;
use worldgen::oracle::bits::Same;
use worldgen::terrain::sample::Sampler;
use worldgen::math::ulp;
use worldgen::unity::{v3, Vec3};

pub fn read_pairs(path: &Path) -> Result<Vec<(Vec3, Vec3)>, String> {
    let bytes = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let floats: Vec<f32> = le::values(&bytes, f32::from_le_bytes).collect();
    Ok(floats.as_chunks::<6>().0.iter().map(|&[px, py, pz, nx, ny, nz]| (v3(px, py, pz), v3(nx, ny, nz))).collect())
}

/// Prints the corner normals and weights behind the first `count` mismatches, which is what a
/// candidate Slerp has to be solved against.
pub fn report(sampler: &Sampler, pairs: &[(Vec3, Vec3)], count: usize) {
    // Sorted by how close the sample sits to a grid vertex: at tx = tz = 0 the three Slerps are
    // identities and the answer IS corner 0, so the smallest weights isolate cell_normal.
    let mut ranked: Vec<&(Vec3, Vec3)> = pairs.iter().collect();
    ranked.sort_by(|a, b| {
        let weight = |p: &(Vec3, Vec3)| {
            let (_, tx, tz) = sampler.normal_corners(p.0);
            tx.max(tz)
        };
        weight(a).partial_cmp(&weight(b)).unwrap()
    });

    let mut shown = 0;
    for (position, expected) in ranked {
        let ours = sampler.get_normal(*position);
        let (corners, tx, tz) = sampler.normal_corners(*position);
        println!(
            "  ({:.4}, {:.4})  tx {tx} tz {tz}\n    ours {ours:?}\n    game {expected:?}",
            position.x, position.z
        );
        for (index, corner) in corners.iter().enumerate() {
            println!("    corner{index} {corner:?}");
        }
        shown += 1;
        if shown >= count {
            return;
        }
    }
}

/// Splits `GetNormal`'s error into "the corner normals are wrong" and "the weights are wrong".
///
/// Now that [`worldgen::unity::slerp`] is exact, the composition above `cell_normal` contributes nothing, so
/// a miss has only those two causes. At `tx = tz = 0` the three Slerps collapse onto corner 0, so
/// an aligned sample tests `cell_normal` alone — and inverting the game's unit normal through
/// `normalize((-dx, normY, -dz))` recovers the gradient it was built from. A gradient that differs
/// by ulps is a rounding difference; one that differs by more is wrong height data, and no amount
/// of float archaeology would have found it.
pub fn attribute(sampler: &Sampler, pairs: &[(Vec3, Vec3)]) {
    let norm_y = sampler.terrain.norm_y();
    // n = (-dx, normY, -dz) / |v|, so normY/n.y is |v| and recovers both differences.
    let gradient = |n: Vec3| {
        let scale = norm_y / n.y;
        (-n.x * scale, -n.z * scale)
    };

    // Slerp only ever interpolates, so the answer's gradient must lie inside the box its four
    // corners span. One that falls outside cannot be explained by any weight, however wrong.
    let (mut misses, mut outside) = (0usize, 0usize);
    let (mut worst_outside, mut worst_inside_ulp) = (0.0f32, 0i64);
    let mut aligned = (0usize, 0usize);
    for (position, want) in pairs {
        let (corners, tx, tz) = sampler.normal_corners(*position);
        if tx == 0.0 && tz == 0.0 {
            aligned.1 += 1;
            aligned.0 += sampler.get_normal(*position).same(*want) as usize;
        }
        if sampler.get_normal(*position).same(*want) {
            continue;
        }
        misses += 1;

        let (want_dx, want_dz) = gradient(*want);
        let ours: Vec<(f32, f32)> = corners.iter().map(|c| gradient(*c)).collect();
        let escape = |value: f32, axis: fn(&(f32, f32)) -> f32| {
            let low = ours.iter().map(axis).fold(f32::INFINITY, f32::min);
            let high = ours.iter().map(axis).fold(f32::NEG_INFINITY, f32::max);
            (low - value).max(value - high).max(0.0)
        };
        let escaped = escape(want_dx, |g| g.0).max(escape(want_dz, |g| g.1));
        if escaped > 0.0 {
            outside += 1;
            worst_outside = worst_outside.max(escaped);
        } else {
            let nearest = ours
                .iter()
                .map(|g| ulp::gap(want_dx, g.0).abs().max(ulp::gap(want_dz, g.1).abs()))
                .min()
                .unwrap_or(0);
            worst_inside_ulp = worst_inside_ulp.max(nearest);
        }
    }

    // The same displacement table that isolated `acos`, applied to the cell coordinates. If a
    // handful of ulps on fx/fz turns misses into exact matches, the corners are right and the
    // weights are the whole story.
    let mut explained = 0usize;
    let mut blamed = [0usize; 3];
    let mut sampled = 0usize;
    for (position, want) in pairs.iter() {
        if sampler.get_normal(*position).same(*want) {
            continue;
        }
        sampled += 1;
        if sampled > 20_000 {
            break;
        }
        const REACH: i32 = 2;
        let mut hit = None;
        for dfx in -REACH..=REACH {
            for dfz in -REACH..=REACH {
                if (dfx, dfz) != (0, 0)
                    && sampler.get_normal_probed(*position, dfx, dfz).same(*want)
                {
                    hit = Some((dfx, dfz));
                }
            }
        }
        if let Some((dfx, dfz)) = hit {
            explained += 1;
            blamed[usize::from(dfx != 0) + usize::from(dfz != 0)] += 1;
        }
    }
    let share = explained as f64 * 100.0 / sampled.max(1) as f64;
    println!("  {explained} / {sampled} misses ({share:.2}%) fixed by <=2 ulp on fx/fz");
    println!("    fx only or fz only {}, both at once {}", blamed[1], blamed[2]);
    normalize_candidates(sampler, pairs);

    println!("  grid-aligned {} / {} — these test cell_normal alone", aligned.0, aligned.1);
    if misses == 0 {
        return;
    }
    let share = outside as f64 * 100.0 / misses as f64;
    println!("  {outside} / {misses} misses ({share:.3}%) lie OUTSIDE the corner gradients");
    println!("    worst escape {worst_outside:.3e} — no weight can produce these; the corners are wrong");
    println!("    misses inside the box reach {worst_inside_ulp} ulp from the nearest corner");
}

/// Which spelling of `TerrainMeta.NormalizeX` the game actually compiled.
///
/// `res - 1` is 4096, a power of two, so `uv * (res - 1)` is exact and displacing `fx` by n ulps is
/// displacing `uv` by n ulps. That makes the oracle a direct measurement of `NormalizeX`: recover
/// the value the game must have had, then score candidate formulas against it.
fn normalize_candidates(sampler: &Sampler, pairs: &[(Vec3, Vec3)]) {
    type Normalize = fn(f32, f32, f32, f32) -> f32;
    let position = sampler.terrain.position;
    let size = sampler.terrain.extent;
    let one_over = sampler.terrain.one_over_size_x();
    let candidates: [(&str, Normalize); 4] = [
        ("(x - p) * k          f32", |x, p, k, _| (x - p) * k),
        ("(x - p) * k          f64", |x, p, k, _| (((x - p) as f64) * k as f64) as f32),
        ("((x - p) as f64) * k f64", |x, p, k, _| ((x as f64 - p as f64) * k as f64) as f32),
        ("(x - p) / size       f32", |x, p, _, s| (x - p) / s),
    ];

    let mut scores = [0usize; 4];
    let (mut tested, mut scanned) = (0usize, 0usize);
    for (world, want) in pairs.iter() {
        if scanned > 200_000 {
            break;
        }
        scanned += 1;
        if sampler.get_normal(*world).same(*want) {
            continue;
        }
        // Only x-attributable misses: an fz displacement would confound the two axes.
        let fixed = (-2i32..=2)
            .find(|&dfx| dfx != 0 && sampler.get_normal_probed(*world, dfx, 0).same(*want));
        let Some(dfx) = fixed else { continue };

        let ours = sampler.normalize_x(world.x);
        let truth = ulp::nudge(ours, dfx);
        tested += 1;
        for (index, (_, formula)) in candidates.iter().enumerate() {
            scores[index] += (formula(world.x, position.x, one_over, size.x) == truth) as usize;
        }
    }

    println!("  NormalizeX spellings against {tested} recovered values:");
    for (index, (name, _)) in candidates.iter().enumerate() {
        let share = scores[index] as f64 * 100.0 / tested.max(1) as f64;
        println!("    {name}  {:>7} ({share:6.2}%)", scores[index]);
    }
}

/// Everything about one sample: the weights, the corners, and where the game's answer sits
/// relative to them. Used on the worst offender, which stays the same under every rounding choice
/// and so cannot be a rounding difference.
pub fn dissect(sampler: &Sampler, position: Vec3, want: Vec3) {
    let last = sampler.terrain.height_res - 1;
    let fx = sampler.normalize_x(position.x) * last as f32;
    let fz = sampler.normalize_z(position.z) * last as f32;
    let (corners, tx, tz) = sampler.normal_corners(position);
    let norm_y = sampler.terrain.norm_y();
    let gradient = |n: Vec3| {
        let scale = norm_y / n.y;
        (-n.x * scale, -n.z * scale)
    };

    println!("\n  worst sample ({}, {})", position.x, position.z);
    println!("    fx {fx:.9} fz {fz:.9}  tx {tx} tz {tz}");
    println!("    ours {:?}\n    game {:?}", sampler.get_normal(position), want);
    let (want_dx, want_dz) = gradient(want);
    println!("    game gradient ({want_dx:.9e}, {want_dz:.9e})");
    for (index, corner) in corners.iter().enumerate() {
        let (dx, dz) = gradient(*corner);
        println!("    corner{index} gradient ({dx:.9e}, {dz:.9e})  {corner:?}");
    }
}

/// End-to-end: how many whole normals the configured model reproduces bit-for-bit. `--search`
/// scores `Slerp` in isolation; this is the one that says whether `GetNormal` is done.
pub fn calibrate(sampler: &Sampler, pairs: &[(Vec3, Vec3)]) -> usize {
    let mut exact = 0usize;
    let mut worst = 0.0f32;
    let mut worst_at = (Vec3::default(), Vec3::default());
    for (position, expected) in pairs {
        let ours = sampler.get_normal(*position);
        if ours.same(*expected) {
            exact += 1;
            continue;
        }
        let delta = (ours - *expected).magnitude();
        if delta > worst {
            worst = delta;
            worst_at = (*position, *expected);
        }
    }

    // Two populations would mean two bugs: a rounding tail near 1e-7 and something structural
    // several decades above it. One population means one cause.
    let mut decades = [0usize; 12];
    for (position, expected) in pairs {
        let delta = (sampler.get_normal(*position) - *expected).magnitude();
        if delta > 0.0 {
            let decade = (-delta.log10()).ceil().clamp(0.0, 11.0) as usize;
            decades[decade] += 1;
        }
    }
    println!("  miss magnitudes by decade:");
    for (decade, count) in decades.iter().enumerate() {
        if *count > 0 {
            println!("    |d| <= 1e-{decade:<2} {count:>8}");
        }
    }

    let share = exact as f64 * 100.0 / pairs.len() as f64;
    println!(
        "  {exact} / {} ({share:.3}%)  worst |d| {worst:.3e} at ({}, {})  {}",
        pairs.len(),
        worst_at.0.x,
        worst_at.0.z,
        sampler.slerp.name(),
    );
    if exact < pairs.len() {
        dissect(sampler, worst_at.0, worst_at.1);
    }
    pairs.len() - exact
}
