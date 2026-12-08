//! Invariants of the terrain ops.
//!
//! - flatten, for each of `terrain` and `height`: every sample outside the region (beyond `d`,
//!   inside any footprint, or on water) is unchanged; in the core (`s <= CORE * d`)
//!   `|after - pad| <= (1 - k) |before - pad| + Q/2`, so at strength Max the core is the pad ± Q/2;
//!   in the blend ring the sample never moves away from the pad and never crosses it.
//! - heightmap: each height-grid layer is `(res - 1) / f + 1` square and equals the input sampled
//!   every f-th sample.
//! - splatmap: each side layer is `res / f` square; u8 planes are the rounded block means,
//!   topology the per-bit block majority.

use crate::formats::mapfile::WorldData;

use super::super::catalog::Catalog;
use super::super::flatten::{self, CORE, LAYERS};
use super::super::geom::{self, QUANTUM};
use super::super::ops::{Flatten, Resolution};
use super::super::resample::{self, BYTE_LAYERS, HEIGHT_LAYERS};
use super::Findings;

pub(super) fn flatten(rule: &Flatten, before: &WorldData, after: &WorldData, catalog: &Catalog, findings: &mut Findings) {
    let (Ok(region), Ok(was)) = (flatten::region(after, catalog, rule), flatten::region(before, catalog, rule)) else {
        return findings.fail("could not rebuild the flatten region".into());
    };
    let pads = |r: &flatten::Region| r.targets.iter().map(|t| t.pad.to_bits()).collect::<Vec<_>>();
    if pads(&region) != pads(&was) || region.cells.len() != was.cells.len() {
        findings.fail("the pad heights or the region moved: the op edited a footprint or the topology".into());
    }
    if region.targets.is_empty() {
        findings.notes.push(format!("no monument matches {:?}; nothing to flatten", rule.target));
    }
    let (k, d, tol) = (rule.strength.factor() as f64, rule.distance as f64, QUANTUM / 2.0 + 1e-9);
    let mut core_worst = 0.0f64;
    for name in LAYERS {
        let (Some(b), Some(a)) = (geom::layer(before, name), geom::layer(after, name)) else { continue };
        if b.is_empty() {
            continue;
        }
        let (b, a) = (geom::shorts(b), geom::shorts(a));
        for cell in 0..b.len() {
            let Some(&(t, s)) = region.cells.get(&cell) else {
                if a[cell] != b[cell] {
                    let (row, col) = (cell / region.res, cell % region.res);
                    findings.fail(format!("{name} ({row}, {col}) changed outside the region"));
                }
                continue;
            };
            let pad = region.targets[t].pad;
            let (gap_before, gap_after) = (geom::metres(b[cell]) - pad, geom::metres(a[cell]) - pad);
            if s <= CORE * d {
                core_worst = core_worst.max(gap_after.abs());
                if gap_after.abs() > (1.0 - k) * gap_before.abs() + tol {
                    findings.fail(format!("{name} cell {cell}: core gap {gap_after:.3} m from {gap_before:.3} m at k {k}"));
                }
            } else if gap_after.abs() > gap_before.abs() + tol || (gap_after * gap_before < 0.0 && gap_after.abs() > tol) {
                findings.fail(format!("{name} cell {cell}: blend moved {gap_before:.3} -> {gap_after:.3} m from the pad"));
            }
        }
    }
    findings.notes.push(format!("{} cells in reach; worst core distance from the pad {core_worst:.3} m (Q/2 = {:.3})",
        region.cells.len(), QUANTUM / 2.0));
}

pub(super) fn heights(r: Resolution, before: &WorldData, after: &WorldData, findings: &mut Findings) {
    let f = r.factor();
    for name in HEIGHT_LAYERS {
        let (Some(b), Some(a)) = (geom::layer(before, name), geom::layer(after, name)) else { continue };
        if b.is_empty() {
            continue;
        }
        let (Some(res), b, a) = (geom::side(b.len(), 1, 2), geom::shorts(b), geom::shorts(a)) else {
            return findings.fail(format!("{name}: input not square"));
        };
        let to = (res - 1) / f + 1;
        if a.len() != to * to {
            findings.fail(format!("{name}: {} samples, want {to}x{to}", a.len()));
            continue;
        }
        if let Some(i) = (0..to * to).find(|i| a[*i] != b[(i / to) * f * res + (i % to) * f]) {
            findings.fail(format!("{name}: sample ({}, {}) is not the input's ({}, {})", i / to, i % to, i / to * f, i % to * f));
        }
        findings.notes.push(format!("{name}: {res} -> {to}"));
    }
}

pub(super) fn splats(r: Resolution, before: &WorldData, after: &WorldData, findings: &mut Findings) {
    let f = r.factor();
    let Some(res) = geom::layer(before, "splat").and_then(|s| geom::side(s.len(), 8, 1)) else {
        return findings.fail("input splat is not 8 square planes".into());
    };
    let to = res / f;
    for name in BYTE_LAYERS {
        let (Some(b), Some(a)) = (geom::layer(before, name), geom::layer(after, name)) else { continue };
        if b.is_empty() {
            continue;
        }
        let planes = b.len() / (res * res);
        if a.len() != planes * to * to {
            findings.fail(format!("{name}: {} bytes, want {planes} planes of {to}x{to}", a.len()));
            continue;
        }
        if let Some(i) = (0..a.len()).find(|&i| a[i] != resample::mean_block(b, res, f, i / (to * to), (i / to) % to, i % to)) {
            findings.fail(format!("{name}: texel {i} is not its block mean"));
        }
    }
    if let (Some(b), Some(a)) = (geom::layer(before, "topology"), geom::layer(after, "topology")) {
        let (b, a) = (geom::ints(b), geom::ints(a));
        if a.len() != to * to {
            findings.fail(format!("topology: {} texels, want {to}x{to}", a.len()));
        } else if let Some(i) = (0..a.len()).find(|&i| a[i] != resample::majority(&b, res, f, i / to, i % to)) {
            findings.fail(format!("topology: texel {i} is not its block majority"));
        }
    }
    findings.notes.push(format!("side layers {res} -> {to}"));
}
