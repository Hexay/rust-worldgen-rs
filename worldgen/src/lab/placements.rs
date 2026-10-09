//! `worldgen-lab placements --input placements.bin [--truth guid]`
//!
//! Reads the `TerrainPlacement` texture bake and reports what came back: per entry the dimensions,
//! the decoded range and the checksum, and across the whole artefact the roles and the entries that
//! came through a block decode. It is the bake's self-check — every entry is decompressed and
//! verified against the FNV-1a the producer recorded, so a bad artefact fails here rather than
//! inside a stage.

use worldgen::formats::bake::placements::{Bake, Kind, Map};

use super::args::Args;
use super::common::fail;

pub fn run(args: &Args) -> usize {
    // The producer and the port have to agree on where a bake for a given bundle lives, and the
    // rule belongs to the port. `--out BUNDLE` prints it, so the producer is told rather than
    // reimplementing the key.
    if let Some(bundle) = args.out.as_ref() {
        match worldgen::formats::bake::placements::cache_path(&[bundle.as_path()]) {
            Ok(path) => println!("{}", path.display()),
            Err(message) => fail(&message),
        }
        return 0;
    }
    let Some(path) = args.input.as_ref() else {
        fail("placements needs --input FILE, or --out BUNDLE to print where its bake belongs")
    };
    let bake = match Bake::open(path) {
        Ok(bake) => bake,
        Err(message) => fail(&message),
    };
    println!("{:<34} {} entries", path.display(), bake.entries.len());

    if let Some(list) = args.coverage.as_ref() {
        return coverage(&bake, list);
    }

    // One guid asked for by name reports in full; otherwise the whole artefact is verified and
    // only the extremes are printed, because 519 rows is not a report.
    if let Some(one) = args.truth.as_ref().and_then(|p| p.to_str()) {
        let map = match bake.load(one) {
            Ok(map) => map,
            Err(message) => fail(&message),
        };
        report(one, &map);
        return 0;
    }

    let (mut failures, mut blocked, mut texels) = (0usize, 0usize, 0u64);
    let mut widest: Option<(String, i32)> = None;
    for entry in &bake.entries {
        match bake.load(&entry.guid) {
            Ok(map) => {
                texels += map.texels() as u64;
                if widest.as_ref().is_none_or(|(_, w)| map.width > *w) {
                    widest = Some((entry.guid.clone(), map.width));
                }
            }
            Err(message) => {
                println!("  FAIL {message}");
                failures += 1;
            }
        }
        if entry.block_decoded {
            blocked += 1;
        }
    }
    println!("  {} texels verified against their checksums", texels);
    println!("  {blocked} entries came through a block decode (BC7/DXT), see bake::placements docs");
    if let Some((guid, _)) = &widest {
        if let Ok(map) = bake.load(guid) {
            report(guid, &map);
        }
    }
    if failures > 0 {
        println!("  {failures} entries failed");
    }
    failures
}

/// Answers "is this guid in the bake" for a list of them, and returns the number that are not.
///
/// This exists because the obvious way to ask — run the whole-artefact report and grep it for a
/// guid — silently answers "absent" for every guid, present or not: that report prints one sample
/// entry, never an index. Grepping *this* output is correct.
fn coverage(bake: &Bake, list: &std::path::Path) -> usize {
    let text = match std::fs::read_to_string(list) {
        Ok(text) => text,
        Err(e) => fail(&format!("{}: {e}", list.display())),
    };
    // Accepts a bare guid per line or `guid<TAB>path`, so a manifest slice pipes straight in.
    let wanted: Vec<(&str, &str)> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| match line.split_once('\t') {
            Some((guid, path)) => (guid.trim(), path.trim()),
            None => (line, ""),
        })
        .collect();

    let (mut missing, mut present, mut slotless) = (0usize, 0usize, 0usize);
    for (guid, path) in &wanted {
        match bake.entry(guid) {
            Some(e) => {
                present += 1;
                println!(
                "  PRESENT  {guid}  {}x{}  {:?}{}  {path}",
                e.width,
                e.height,
                e.kind,
                if e.block_decoded { " block-decoded" } else { "" }
                );
            }
            None => {
                // `watertexture` and `normaltexture` are not in the bake and never will be:
                // `ApplyWater` is empty in both `Monument` and `Mountain`, and no `Apply*` override
                // reads a normal map. Saying "absent" flatly would send the next person hunting for
                // a bundle that does not need finding.
                if path.contains("watertexture") || path.contains("normaltexture") {
                    slotless += 1;
                    println!("  N/A      {guid}  not a TerrainPlacement slot  {path}");
                } else {
                    println!("  ABSENT   {guid}  {path}");
                    missing += 1;
                }
            }
        }
    }
    println!(
        "  {present} present, {missing} absent, {slotless} not a slot, of {} asked",
        wanted.len()
    );
    missing
}

fn report(guid: &str, map: &Map) {
    println!("\n  {guid}  {}x{}  {:?}", map.width, map.height, map.kind);
    match map.kind {
        Kind::Short => {
            let (mut lo, mut hi, mut nonzero) = (i32::MAX, i32::MIN, 0usize);
            for y in 0..map.height {
                for x in 0..map.width {
                    let s = map.get_short(x, y);
                    lo = lo.min(s);
                    hi = hi.max(s);
                    nonzero += usize::from(s != 0);
                }
            }
            println!("  short range   {lo}..{hi}   as height01 {} .. {}",
                lo as f32 * 3.051944E-05, hi as f32 * 3.051944E-05);
            println!("  nonzero       {nonzero}/{}", map.texels());
            println!("  centre        {}", map.get_half(map.width / 2, map.height / 2));
        }
        Kind::Int => {
            let mut mask = 0i32;
            for y in 0..map.height {
                for x in 0..map.width {
                    mask |= map.get_int(x, y);
                }
            }
            println!("  topology bits {mask:#x}");
        }
        _ => {
            let centre = map.get_interpolated_vector(0.5, 0.5);
            println!("  centre vector {centre:?}");
        }
    }
    println!("  fnv1a64       {:016x}", worldgen::formats::bake::placements::fnv1a(map.stored()));
}
