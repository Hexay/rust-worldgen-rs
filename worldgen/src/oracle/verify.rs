//! Byte-diff against the probe's per-stage snapshots.
//!
//! Reports both the byte count and, for 16-bit layers, the largest element delta: a port that is
//! off by one quantisation step everywhere and one that is structurally wrong look identical in a
//! byte count and completely different here.

use std::fs;
use std::path::Path;

use crate::formats::le;
use crate::math::ulp;

pub fn layer(name: &str, actual: &[u8], expected: &[u8], element: usize) -> bool {
    if actual.len() != expected.len() {
        println!("  {name:9} LENGTH {} != {} expected", actual.len(), expected.len());
        return false;
    }

    let differing = actual.iter().zip(expected).filter(|(a, b)| a != b).count();
    if differing == 0 {
        println!("  {name:9} EXACT  ({} bytes)", actual.len());
        return true;
    }

    let first = actual.iter().zip(expected).position(|(a, b)| a != b).unwrap();
    print!(
        "  {name:9} {differing} of {} bytes differ ({:.4}%), first at offset {first}",
        actual.len(),
        differing as f64 * 100.0 / actual.len() as f64
    );

    if element == 2 {
        let worst = le::values(actual, i16::from_le_bytes)
            .zip(le::values(expected, i16::from_le_bytes))
            .map(|(a, b)| (a as i32 - b as i32).abs())
            .max()
            .unwrap_or(0);
        print!(", max element delta {worst}");
    }

    println!();
    false
}

/// Per-cell detail for the cells that disagree.
///
/// The question this answers: is the float one ulp from a truncation boundary (a rounding
/// difference — FMA fusion, or a transcendental's last bit), or is it a real amount away (the
/// simulation diverged at that cell)? Clustering says the same thing spatially: erosion couples
/// neighbours, so a mid-simulation divergence spreads and isolated cells do not.
pub fn explain(
    actual: &[i16],
    expected: &[i16],
    metres: &[f32],
    min_height: &[f32],
    res: usize,
    limit: usize,
) {
    let differing: Vec<usize> = (0..actual.len())
        .filter(|&i| actual[i] != expected[i])
        .collect();

    let clustered = differing
        .iter()
        .filter(|&&i| {
            [i.wrapping_sub(1), i + 1, i.wrapping_sub(res), i + res]
                .iter()
                .any(|n| differing.binary_search(n).is_ok())
        })
        .count();

    println!(
        "  {} cells differ, {clustered} of them adjacent to another differing cell",
        differing.len()
    );

    // Whether the height float itself is wrong, or only the conversion's rounding, is settled by
    // testing both candidate conversions against the expected value.
    let mut fused_ok = 0;
    let mut plain_ok = 0;
    let mut ulps = Vec::new();

    for &i in &differing {
        let normalized = 0.001f32 * (metres[i] + 500.0);
        if normalized.mul_add(32766.0, 0.5) as i32 as i16 == expected[i] {
            fused_ok += 1;
        }
        if (normalized * 32766.0 + 0.5) as i32 as i16 == expected[i] {
            plain_ok += 1;
        }
        // How far our height is from the nearest float that would quantise to theirs.
        let boundary = (expected[i] as f32 - 0.5) / 32766.0;
        ulps.push(((normalized - boundary) / ulp::spacing(normalized)).abs());
    }

    ulps.sort_by(|a, b| a.partial_cmp(b).unwrap());
    println!(
        "  conversion alone explains: {fused_ok}/{} fused, {plain_ok}/{} unfused",
        differing.len(),
        differing.len()
    );

    // Rows above 2^24/res are where the angle job's float4 indices stop being exact.
    let first_inexact_row = (1 << 24) / res + 1;
    let above = differing.iter().filter(|&&i| i / res >= first_inexact_row).count();
    println!(
        "  rows {}..{} (float-index rows start at {first_inexact_row}, {above} cells at or above)",
        differing.first().map_or(0, |&i| i / res),
        differing.last().map_or(0, |&i| i / res),
    );
    println!("      index      x     z    ours  theirs      metres     normalized  at min?");

    for &i in differing.iter().take(limit) {
        println!(
            "  {i:9}  {:5} {:5}  {:6} {:7}  {:>11.6}  {:>13.9}  {}",
            i % res,
            i / res,
            actual[i],
            expected[i],
            metres[i],
            0.001f32 * (metres[i] + 500.0),
            if (metres[i] - min_height[i]).abs() < 1e-6 { "yes" } else { "" },
        );
    }
}

/// Compares per-iteration hashes against the probe's `erosion/iterations.txt`.
///
/// The point of iteration hashes is that the final map cannot say *when* a port diverged, and in a
/// 512-step feedback loop that is the only question worth asking: a difference in iteration 0 is a
/// mistranscribed formula, one in iteration 300 is drift.
pub fn iterations(ours: &[[u64; 6]], names: &[&str; 6], truth: &Path) -> bool {
    let text = match fs::read_to_string(truth) {
        Ok(text) => text,
        Err(error) => {
            println!("  iters     cannot read {} — {error}", truth.display());
            return false;
        }
    };

    // `-` is an array the build no longer has (27148878 dropped the angle map): never compared.
    let theirs: Vec<(usize, Vec<Option<u64>>)> = text
        .lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let iteration = parts.next()?.parse().ok()?;
            let hashes: Vec<Option<u64>> = parts
                .map(|h| if h == "-" { Some(None) } else { u64::from_str_radix(h, 16).ok().map(Some) })
                .collect::<Option<_>>()?;
            Some((iteration, hashes))
        })
        .filter(|(_, hashes)| hashes.len() == 6)
        .collect();

    if theirs.is_empty() {
        println!("  iters     no hashes in {}", truth.display());
        return false;
    }

    let compared = ours.len().min(theirs.len());
    let checked: Vec<&str> = (0..6).filter(|&k| theirs[0].1[k].is_some()).map(|k| names[k]).collect();
    for (index, (iteration, hashes)) in theirs.iter().take(compared).enumerate() {
        let differing: Vec<&str> =
            (0..6).filter(|&k| hashes[k].is_some_and(|h| ours[index][k] != h)).map(|k| names[k]).collect();
        if differing.is_empty() {
            continue;
        }

        println!(
            "  iters     iteration {iteration} of {compared} first differs in: {}",
            differing.join(", ")
        );
        for k in 0..6 {
            let Some(h) = hashes[k] else { continue };
            println!(
                "            {:9} {:016x} {} {:016x}",
                names[k],
                ours[index][k],
                if ours[index][k] == h { "==" } else { "!=" },
                h
            );
        }
        println!(
            "            for cell detail: probe with MAPX_EROSION_TRACE=hash,dump={iteration} \
             then --dump-iters {iteration}"
        );
        return false;
    }

    println!("  iters     EXACT  ({compared} iterations: {})", checked.join(", "));
    ours.len() == theirs.len()
}

/// Cell-level diff of one iteration's float array against the probe's dump.
pub fn iteration_dump(
    iteration: usize,
    name: &str,
    ours: &[f32],
    truth: &Path,
    res: usize,
    limit: usize,
) {
    let bytes = match fs::read(truth) {
        Ok(bytes) => bytes,
        Err(error) => {
            println!("  iter {iteration:3}  cannot read {} — {error}", truth.display());
            return;
        }
    };

    let theirs: Vec<f32> = le::values(&bytes, f32::from_le_bytes).collect();

    if theirs.len() != ours.len() {
        println!("  iter {iteration:3} {name:7} LENGTH {} != {} expected", ours.len(), theirs.len());
        return;
    }

    let differing: Vec<usize> = (0..ours.len())
        .filter(|&i| ours[i].to_bits() != theirs[i].to_bits())
        .collect();

    if differing.is_empty() {
        println!("  iter {iteration:3} {name:7} EXACT");
        return;
    }

    // flux carries four components per cell, so the index is unpacked rather than assumed flat.
    let components = (ours.len() / (res * res)).max(1);

    println!("  iter {iteration:3} {name:7} {} values differ", differing.len());
    println!("        index      x     z  k            ours          theirs   ulp");
    for &i in differing.iter().take(limit) {
        let cell = i / components;
        let gap = ulp::gap(ours[i], theirs[i]);
        println!(
            "  {i:11}  {:5} {:5}  {}  {:>14.9}  {:>14.9}  {gap:+}",
            cell % res,
            cell / res,
            i % components,
            ours[i],
            theirs[i],
        );
    }
}
