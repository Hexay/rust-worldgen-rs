//! Ours against the game's `.map`, layer by layer and cell by cell.

use worldgen::formats::mapfile::Map;

use super::records;

/// Two `.map` files side by side, layer by layer.
///
/// The first thing anyone asks of a generated map is "how far off is it", and a byte count of the
/// whole file cannot answer that: the container is LZ4-compressed, so one wrong cell moves every
/// byte after it and a whole-file diff reports 100% either way. Per layer, and within a layer per
/// element, is the only reading that separates "one stage is wrong" from "everything is wrong".
pub(super) fn compare(ours: &Map, theirs: &Map) -> usize {
    println!("\n  compare: ours against the game's");
    let mut failures = 0;
    for t in &theirs.world.maps {
        let Some(o) = ours.world.maps.iter().find(|m| m.name == t.name) else {
            println!("    {:10} MISSING from ours", t.name);
            failures += 1;
            continue;
        };
        if o.data.len() != t.data.len() {
            println!(
                "    {:10} SIZE {} vs {} — a different shape, not a different value",
                t.name,
                o.data.len(),
                t.data.len()
            );
            failures += 1;
            continue;
        }
        let differing = o.data.iter().zip(&t.data).filter(|(a, b)| a != b).count();
        if differing == 0 {
            println!("    {:10} EXACT ({} bytes)", t.name, t.data.len());
        } else {
            println!(
                "    {:10} {differing} of {} bytes differ ({:.4}%), first at {}",
                t.name,
                t.data.len(),
                differing as f64 * 100.0 / t.data.len() as f64,
                o.data.iter().zip(&t.data).position(|(a, b)| a != b).unwrap_or(0)
            );
            scatter(&t.name, &o.data, &t.data, ours.world.size);
            pinpoint(&t.name, &o.data, &t.data, ours.world.size, differing);
            if t.name == "topology" {
                bitwise(&o.data, &t.data);
            }
            failures += 1;
        }
    }
    for o in &ours.world.maps {
        if !theirs.world.maps.iter().any(|m| m.name == o.name) {
            println!("    {:10} ours only — the game's file has no such layer", o.name);
            failures += 1;
        }
    }
    failures += records::prefabs(&ours.world.prefabs, &theirs.world.prefabs);
    failures += records::paths(&ours.world.paths, &theirs.world.paths);
    failures
}

/// A layer is square, so its element width is whatever makes the byte count a perfect square. A
/// length that is not a recognised width yields `None` rather than a guess.
fn layout(len: usize) -> Option<(usize, usize)> {
    let cells = |width: usize| {
        let count = len / width;
        let side = (count as f64).sqrt().round() as usize;
        (side * side == count && side * side * width == len).then_some((side, width))
    };
    cells(2).or_else(|| cells(1)).or_else(|| cells(4))
}

/// Every differing cell by name, once a residual is small enough to list.
///
/// The 8x8 [`scatter`] is the right reading for thousands of cells and useless for seven: it puts
/// them all in one block and says 0.1%. Below the threshold the individual cells ARE the evidence —
/// whether they are adjacent (one footprint) or scattered (one arithmetic fault), and by how much
/// each is off. A delta of +/-1 is a rounding edge; a large one is a different value entirely.
fn pinpoint(name: &str, ours: &[u8], theirs: &[u8], size: u32, differing: usize) {
    const LIMIT: usize = 64;
    let Some((side, width)) = layout(ours.len()) else { return };
    if differing == 0 || differing > LIMIT * width {
        return;
    }
    let value = |data: &[u8], at: usize| match width {
        1 => data[at] as i64,
        2 => u16::from_le_bytes([data[at], data[at + 1]]) as i64,
        _ => i32::from_le_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]]) as i64,
    };
    println!("      {name} cell by cell (col is +x, row is +z, both 0-based over {side}):");
    for index in 0..side * side {
        let at = index * width;
        if ours[at..at + width] == theirs[at..at + width] {
            continue;
        }
        let (row, col) = (index / side, index % side);
        // The map spans [-size/2, size/2] over `side - 1` intervals, so cell 0 is the far edge and
        // not the first sample inside it.
        let world = |i: usize| (i as f64 / (side - 1) as f64 - 0.5) * size as f64;
        let (o, t) = (value(ours, at), value(theirs, at));
        println!(
            "        [{row:4},{col:4}]  x {:8.2}  z {:8.2}   ours {o:7}  theirs {t:7}  delta {:+}",
            world(col),
            world(row),
            o - t
        );
    }
}

/// Where a layer's differing cells actually are, as an 8x8 grid of percentages.
///
/// `first at N` names one cell and nothing else, and a residual quoted as a single percentage hides
/// its shape: 8.66% spread evenly is a rounding fault, 8.66% in three blocks is a stage with a
/// footprint. This is the cheapest thing that tells them apart, and it reads as a map — row 0 is
/// z = -size/2.
///
/// The cell size is inferred from the byte count, because a layer is square and its element width is
/// whatever makes it so. A layer that is not a recognised width is skipped rather than guessed at.
fn scatter(name: &str, ours: &[u8], theirs: &[u8], size: u32) {
    let Some((side, width)) = layout(ours.len()) else {
        return;
    };

    const N: usize = 8;
    let mut blocks = [[0usize; N]; N];
    let mut totals = [[0usize; N]; N];
    for index in 0..side * side {
        let (row, col) = (index / side, index % side);
        let (br, bc) = (row * N / side, col * N / side);
        totals[br][bc] += 1;
        let at = index * width;
        if ours[at..at + width] != theirs[at..at + width] {
            blocks[br][bc] += 1;
        }
    }

    println!("      {name} by region, % of cells differing ({size} m across, row 0 is -z):");
    for br in 0..N {
        let row: Vec<String> = (0..N)
            .map(|bc| {
                let total = totals[br][bc].max(1);
                let pct = blocks[br][bc] as f64 * 100.0 / total as f64;
                if blocks[br][bc] == 0 {
                    "    .".to_string()
                } else {
                    format!("{pct:5.1}")
                }
            })
            .collect();
        println!("        {}", row.join(" "));
    }
}

/// Which topology *bits* differ, and in which direction.
///
/// A region picture localises a residual in space; this localises it in the flag set, and each flag
/// has one or two writers. "extra" is a bit the port set and the game did not, "missing" the
/// reverse — the direction separates a stage that over-stamps from one that never ran.
fn bitwise(ours: &[u8], theirs: &[u8]) {
    let word = |data: &[u8], at: usize| {
        i32::from_le_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]])
    };
    let mut extra = [0usize; 32];
    let mut missing = [0usize; 32];
    for at in (0..theirs.len()).step_by(4) {
        let delta = word(ours, at) ^ word(theirs, at);
        if delta == 0 {
            continue;
        }
        let mine = word(ours, at);
        for bit in 0..32 {
            if delta & (1 << bit) == 0 {
                continue;
            }
            if mine & (1 << bit) != 0 {
                extra[bit] += 1;
            } else {
                missing[bit] += 1;
            }
        }
    }
    println!("      topology by flag (cells the port sets and the game does not, and the reverse):");
    for (name, mask) in worldgen::terrain::flags::TOPOLOGIES {
        let bit = mask.trailing_zeros() as usize;
        if extra[bit] == 0 && missing[bit] == 0 {
            continue;
        }
        println!("        {name:12} extra {:7}  missing {:7}", extra[bit], missing[bit]);
    }
}
