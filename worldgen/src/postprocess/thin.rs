//! `blockedPrefabs {name, percent}` and `nearbyPrefabRules`: delete prefabs from the finished list.
//!
//! Deleting afterwards is not the game's `PrefabBlacklist`: later stages already reacted to the
//! deleted prefab (decor avoided it, terrain modifiers ran). That is the RustMaps semantic.

use std::collections::BTreeSet;

use crate::formats::mapfile::{PrefabData, WorldData};

use super::catalog::Catalog;
use super::geom::{anchors, Footprint};
use super::ops::{Remove, Thin};

/// Indices into `world.prefabs` an op matched, and the subset it removes.
pub struct Selection {
    pub candidates: Vec<usize>,
    pub removed: BTreeSet<usize>,
}

pub fn remove_candidates(world: &WorldData, catalog: &Catalog, rule: &Remove) -> Vec<usize> {
    (0..world.prefabs.len()).filter(|&i| matches(catalog, &world.prefabs[i], &rule.name)).collect()
}

/// Matches within `distance` of any anchor's footprint, never an anchor itself.
pub fn thin_candidates(world: &WorldData, catalog: &Catalog, rule: &Thin) -> Vec<usize> {
    let anchors = anchors(world, catalog, &rule.around);
    let anchor_ids: BTreeSet<usize> = anchors.iter().map(|(i, _)| *i).collect();
    (0..world.prefabs.len())
        .filter(|i| !anchor_ids.contains(i))
        .filter(|&i| matches(catalog, &world.prefabs[i], &rule.name))
        .filter(|&i| within(&world.prefabs[i], &anchors, rule.distance as f64))
        .collect()
}

pub fn within(prefab: &PrefabData, anchors: &[(usize, Footprint)], distance: f64) -> bool {
    let (x, z) = (prefab.position.x as f64, prefab.position.z as f64);
    anchors.iter().any(|(_, f)| f.distance(x, z) <= distance)
}

pub fn matches(catalog: &Catalog, prefab: &PrefabData, name: &str) -> bool {
    catalog.path(prefab.id).is_some_and(|p| p.contains(name))
}

/// `round(n * percent / 100)` of the candidates, ranked by a hash of the seed, the rule and the
/// prefab itself — stable under any reordering of the list.
pub fn select(world: &WorldData, candidates: Vec<usize>, percent: u8, seed: u32, rule: usize) -> Selection {
    let take = removed_count(candidates.len(), percent);
    let mut ranked: Vec<(u64, usize)> =
        candidates.iter().map(|&i| (rank(&world.prefabs[i], seed, rule), i)).collect();
    ranked.sort_unstable();
    let removed = ranked.iter().take(take).map(|(_, i)| *i).collect();
    Selection { candidates, removed }
}

pub fn removed_count(n: usize, percent: u8) -> usize {
    (n * percent as usize + 50) / 100
}

fn rank(prefab: &PrefabData, seed: u32, rule: usize) -> u64 {
    let p = prefab.position;
    let mut h = (seed as u64) << 32 | rule as u64;
    for word in [prefab.id, p.x.to_bits(), p.y.to_bits(), p.z.to_bits()] {
        h = splitmix(h ^ word as u64);
    }
    h
}

fn splitmix(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9E3779B97F4A7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
    z ^ (z >> 31)
}

pub fn apply(world: &mut WorldData, removed: &BTreeSet<usize>) {
    let mut index = 0;
    world.prefabs.retain(|_| {
        let keep = !removed.contains(&index);
        index += 1;
        keep
    });
}
