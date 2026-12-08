//! Prefabs and paths, record by record — the half of a `.map` the layer compare cannot see.
//!
//! Bits, not values: the file is what gets compared, and `-0.0` against `0.0` is a different file.
//! Prefabs are compared in order first; when that fails, again as a multiset, because "the same
//! records in another order" and "different records" need different fixes.

use std::collections::BTreeMap;

use worldgen::formats::mapfile::proto::{PathData, PrefabData, Vector};

type Key = (String, u32, [u32; 9]);

fn bits(v: &Vector) -> [u32; 3] {
    [v.x.to_bits(), v.y.to_bits(), v.z.to_bits()]
}

fn key(p: &PrefabData) -> Key {
    let [a, b, c] = bits(&p.position);
    let [d, e, f] = bits(&p.rotation);
    let [g, h, i] = bits(&p.scale);
    (p.category.clone(), p.id, [a, b, c, d, e, f, g, h, i])
}

/// 0 when both lists are bit-identical in order; otherwise prints where they part and returns 1.
pub fn prefabs(ours: &[PrefabData], theirs: &[PrefabData]) -> usize {
    let first = ours.iter().zip(theirs).position(|(a, b)| key(a) != key(b));
    if first.is_none() && ours.len() == theirs.len() {
        println!("    prefabs    EXACT ({} records, in order)", ours.len());
        return 0;
    }
    println!(
        "    prefabs    {} ours vs {} theirs, first difference at record {}",
        ours.len(),
        theirs.len(),
        first.unwrap_or(ours.len().min(theirs.len()))
    );

    let mut balance: BTreeMap<Key, i64> = BTreeMap::new();
    for p in ours {
        *balance.entry(key(p)).or_default() += 1;
    }
    for p in theirs {
        *balance.entry(key(p)).or_default() -= 1;
    }
    balance.retain(|_, n| *n != 0);
    if balance.is_empty() {
        println!("      same multiset — the records match and only their order differs");
        return 1;
    }
    // Grouped by (category, id): a whole missing pass shows as one prefab family, a precision
    // residual as matched +1/-1 pairs within one.
    let mut by_prefab: BTreeMap<(String, u32), (i64, i64)> = BTreeMap::new();
    for ((category, id, _), n) in &balance {
        let entry = by_prefab.entry((category.clone(), *id)).or_default();
        if *n > 0 {
            entry.0 += n;
        } else {
            entry.1 -= n;
        }
    }
    let (extra, missing): (i64, i64) = by_prefab.values().fold((0, 0), |(a, b), (o, t)| (a + o, b + t));
    println!("      {extra} records ours only, {missing} theirs only, across {} prefab ids", by_prefab.len());
    let mut rows: Vec<_> = by_prefab.into_iter().collect();
    rows.sort_by_key(|(_, (o, t))| -(o + t));
    for ((category, id), (o, t)) in rows.iter().take(12) {
        println!("        {category:16} id {id:>10}  ours-only {o:>6}  theirs-only {t:>6}");
    }
    let differing = ours.iter().zip(theirs).enumerate().filter(|(_, (a, b))| key(a) != key(b));
    for (at, (a, b)) in differing.take(6) {
        println!("      record {at}");
        for (side, p) in [("ours", a), ("theirs", b)] {
            println!(
                "        {side:6} {} {} pos {:?} rot {:?} scale {:?}",
                p.category, p.id, [p.position.x, p.position.y, p.position.z],
                [p.rotation.x, p.rotation.y, p.rotation.z], [p.scale.x, p.scale.y, p.scale.z]
            );
        }
    }
    1
}

/// 0 when every path matches field for field and in order. Paths are paired by name (and occurrence), so a wrong
/// order is reported once rather than as every path differing.
pub fn paths(ours: &[PathData], theirs: &[PathData]) -> usize {
    let mut failures = 0;
    if ours.len() != theirs.len() {
        println!("    paths      COUNT {} ours vs {} theirs", ours.len(), theirs.len());
        failures += 1;
    }
    let in_order = ours.iter().map(|p| &p.name).eq(theirs.iter().map(|p| &p.name));
    if !in_order {
        let order = |list: &[PathData]| list.iter().take(6).map(|p| p.name.as_str()).collect::<Vec<_>>().join(", ");
        println!("    paths      ORDER differs — ours {} …; theirs {} …", order(ours), order(theirs));
        failures += 1;
    }
    let mut differing = 0;
    // Names repeat — GenerateRailSiding names by `Rails.Count`, so 4500/98765 holds two "Rail 14" —
    // so the k-th path of a name pairs with ours' k-th of that name.
    let mut seen: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
    for b in theirs {
        let nth = seen.entry(b.name.as_str()).or_default();
        let k = *nth;
        *nth += 1;
        let found = match ours.iter().filter(|a| a.name == b.name).nth(k) {
            None => Some("missing from ours".to_string()),
            Some(a) => first_difference(a, b),
        };
        if let Some(field) = found {
            differing += 1;
            if differing <= 10 {
                println!("    path {:14} differs first in {field}", b.name);
            }
        }
    }
    let nodes: usize = theirs.iter().map(|p| p.nodes.len()).sum();
    if differing == 0 {
        println!("    paths      contents EXACT ({} paths, {nodes} nodes)", theirs.len());
    } else {
        println!("    paths      {differing} of {} differ in contents", theirs.len());
        failures += 1;
    }
    failures
}

fn first_difference(a: &PathData, b: &PathData) -> Option<String> {
    if a.name != b.name {
        return Some(format!("name ({} vs {})", a.name, b.name));
    }
    let flags = [("spline", a.spline, b.spline), ("start", a.start, b.start), ("end", a.end, b.end)];
    if let Some((name, ..)) = flags.iter().find(|(_, x, y)| x != y) {
        return Some(name.to_string());
    }
    let floats = [
        ("width", a.width, b.width),
        ("inner_padding", a.inner_padding, b.inner_padding),
        ("outer_padding", a.outer_padding, b.outer_padding),
        ("inner_fade", a.inner_fade, b.inner_fade),
        ("outer_fade", a.outer_fade, b.outer_fade),
        ("random_scale", a.random_scale, b.random_scale),
        ("mesh_offset", a.mesh_offset, b.mesh_offset),
        ("terrain_offset", a.terrain_offset, b.terrain_offset),
    ];
    if let Some((name, ..)) = floats.iter().find(|(_, x, y)| x.to_bits() != y.to_bits()) {
        return Some(name.to_string());
    }
    let ints = [("splat", a.splat, b.splat), ("topology", a.topology, b.topology), ("hierarchy", a.hierarchy, b.hierarchy)];
    if let Some((name, ..)) = ints.iter().find(|(_, x, y)| x != y) {
        return Some(name.to_string());
    }
    if a.nodes.len() != b.nodes.len() {
        return Some(format!("node count ({} vs {})", a.nodes.len(), b.nodes.len()));
    }
    a.nodes
        .iter()
        .zip(&b.nodes)
        .position(|(x, y)| bits(x) != bits(y))
        .map(|at| format!("node {at} ({:?} vs {:?})", a.nodes[at], b.nodes[at]))
}
