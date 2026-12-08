//! `flattenTerrain` (scope `FromMonument`): pull the terrain around each target monument toward its
//! pad height.
//!
//! - Pad height: the median `terrain` height inside the monument's footprint (`MonumentInfo.Bounds`
//!   in XZ), or the prefab's own y when the bounds are empty. The footprint itself is never edited.
//! - A cell at footprint distance `s` in `(0, d]` moves `w(s)` of the way to the pad: `w = k` (the
//!   strength factor) out to `CORE * d`, then a smoothstep down to 0 at `d`. A cell in reach of two
//!   targets follows the nearer one.
//! - Never edited: cells inside any other monument's footprint, and water cells (topology OCEAN,
//!   RIVER or LAKE) — raising a seabed under an OCEAN flag would leave the two layers disagreeing.
//! - `terrain` (what the server loads) and `height` are both edited, each from its own value.

use std::collections::HashMap;

use crate::formats::mapfile::WorldData;

use super::catalog::Catalog;
use super::geom::{self, all_footprints, anchors, Footprint, TOPOLOGY_WATER};
use super::ops::Flatten;

/// Share of `d` that gets the full strength.
pub const CORE: f64 = 0.75;
pub const LAYERS: [&str; 2] = ["terrain", "height"];

pub struct Target {
    pub prefab: usize,
    pub footprint: Footprint,
    pub pad: f64,
}

/// The cells a rule may touch, each with its nearest target and footprint distance.
pub struct Region {
    pub res: usize,
    pub targets: Vec<Target>,
    pub cells: HashMap<usize, (usize, f64)>,
}

pub fn region(world: &WorldData, catalog: &Catalog, rule: &Flatten) -> Result<Region, String> {
    let heights = height_source(world)?;
    let res = geom::side(heights.len() * 2, 1, 2).ok_or("the height layer is not square")?;
    let size = world.size;
    let topology = geom::layer(world, "topology").map(geom::ints).unwrap_or_default();
    let topo_res = geom::side(topology.len() * 4, 1, 4);

    let mut targets = Vec::new();
    for (prefab, footprint) in anchors(world, catalog, &rule.target) {
        let pad = pad(&heights, res, size, &footprint).unwrap_or(world.prefabs[prefab].position.y as f64);
        targets.push(Target { prefab, footprint, pad });
    }
    let blockers: Vec<Footprint> = all_footprints(world, catalog).into_iter()
        .filter(|(i, _)| !targets.iter().any(|t| t.prefab == *i))
        .map(|(_, f)| f)
        .collect();

    let d = rule.distance as f64;
    let step = size as f64 / (res - 1) as f64;
    let mut cells: HashMap<usize, (usize, f64)> = HashMap::new();
    for (t, target) in targets.iter().enumerate() {
        let reach = target.footprint.reach(d);
        let (cx, cz) = target.footprint.center;
        let near: Vec<&Footprint> = blockers.iter()
            .filter(|b| ((b.center.0 - cx).powi(2) + (b.center.1 - cz).powi(2)).sqrt() <= reach + b.reach(0.0))
            .collect();
        let index = |v: f64| ((v + size as f64 / 2.0) / step).round() as isize;
        let clamp = |i: isize| i.clamp(0, res as isize - 1) as usize;
        for row in clamp(index(cz - reach))..=clamp(index(cz + reach)) {
            for col in clamp(index(cx - reach))..=clamp(index(cx + reach)) {
                let (x, z) = geom::sample_xz(row, col, res, size);
                let s = target.footprint.distance(x, z);
                if s <= 0.0 || s > d {
                    continue;
                }
                let cell = row * res + col;
                if cells.get(&cell).is_some_and(|&(_, best)| best <= s) {
                    continue;
                }
                if near.iter().any(|b| b.distance(x, z) <= 0.0) {
                    continue;
                }
                if let Some(tres) = topo_res {
                    let (tr, tc) = geom::texel(x, z, tres, size);
                    if topology[tr * tres + tc] & TOPOLOGY_WATER != 0 {
                        continue;
                    }
                }
                cells.insert(cell, (t, s));
            }
        }
    }
    Ok(Region { res, targets, cells })
}

/// `terrain` when the map has one, else `height`.
pub fn height_source(world: &WorldData) -> Result<Vec<i16>, String> {
    LAYERS.iter().filter_map(|name| geom::layer(world, name)).find(|l| !l.is_empty())
        .map(geom::shorts).ok_or("the map has no terrain or height layer".into())
}

fn pad(heights: &[i16], res: usize, size: u32, footprint: &Footprint) -> Option<f64> {
    let step = size as f64 / (res - 1) as f64;
    let reach = footprint.reach(0.0);
    let (cx, cz) = footprint.center;
    let index = |v: f64| (((v + size as f64 / 2.0) / step).round() as isize).clamp(0, res as isize - 1) as usize;
    let mut inside = Vec::new();
    for row in index(cz - reach)..=index(cz + reach) {
        for col in index(cx - reach)..=index(cx + reach) {
            let (x, z) = geom::sample_xz(row, col, res, size);
            if footprint.distance(x, z) <= 0.0 {
                inside.push(heights[row * res + col]);
            }
        }
    }
    if inside.is_empty() {
        return None;
    }
    inside.sort_unstable();
    Some(geom::metres(inside[inside.len() / 2]))
}

/// Share of the gap to the pad closed at footprint distance `s`.
pub fn weight(s: f64, d: f64, k: f64) -> f64 {
    let t = s / d;
    if t <= CORE {
        return k;
    }
    let u = ((t - CORE) / (1.0 - CORE)).clamp(0.0, 1.0);
    k * (1.0 - u * u * (3.0 - 2.0 * u))
}

/// Returns the number of cells moved.
pub fn apply(world: &mut WorldData, catalog: &Catalog, rule: &Flatten) -> Result<(Region, usize), String> {
    let region = region(world, catalog, rule)?;
    let k = rule.strength.factor() as f64;
    let d = rule.distance as f64;
    let mut moved = 0;
    for name in LAYERS {
        let Some(bytes) = geom::layer_mut(world, name).filter(|l| !l.is_empty()) else { continue };
        if bytes.len() != region.res * region.res * 2 {
            return Err(format!("{name} is not {0}x{0}", region.res));
        }
        for (&cell, &(t, s)) in &region.cells {
            let old = i16::from_le_bytes([bytes[cell * 2], bytes[cell * 2 + 1]]);
            let h = geom::metres(old);
            let new = geom::raw(h + weight(s, d, k) * (region.targets[t].pad - h));
            if new != old {
                bytes[cell * 2..cell * 2 + 2].copy_from_slice(&new.to_le_bytes());
                moved += 1;
            }
        }
    }
    Ok((region, moved))
}
