//! The `.map` writer's oracle. The ground truth is a file the game already wrote, so no new run is
//! needed: read it, re-serialise it, and compare bytes.
//!
//! Three checks, in increasing strength:
//!   1. round trip — the file's own contents through our writer must reproduce it byte for byte;
//!   2. control — one flipped byte in one layer must change the output, or check 1 measured
//!      nothing;
//!   3. rebuild — every layer taken from the capture, substituted into the container, must still
//!      reproduce the file. That is the claim that `(seed, size)` can emit a `.map`.

use std::path::Path;

use worldgen::formats::mapfile::{self, Map};

use super::args::Args;
use super::common::fail;

mod compare;
mod rebuild;
mod records;

use compare::compare;
use rebuild::rebuild;

pub fn run(args: &Args) -> usize {
    let path = match &args.input {
        Some(path) => path.clone(),
        None => fail("mapfile needs --input <file.map>"),
    };
    let bytes = std::fs::read(&path).unwrap_or_else(|e| fail(&format!("{}: {e}", path.display())));
    let map = match mapfile::read(&bytes) {
        Ok(map) => map,
        Err(error) => {
            eprintln!("  {}: {error}", path.display());
            return survey(&bytes, args.trace.as_deref());
        }
    };

    describe(&path, &bytes, &map);
    let mut failures = 0;
    // `--truth` here means "the file ours is measured against", the same sense `chain --truth` uses.
    if let Some(truth) = &args.truth {
        let theirs = std::fs::read(truth)
            .map_err(|e| format!("{}: {e}", truth.display()))
            .and_then(|b| mapfile::read(&b));
        match theirs {
            Ok(theirs) => failures += compare(&map, &theirs),
            Err(error) => {
                println!("  compare: {error}");
                failures += 1;
            }
        }
    }
    failures += round_trip(&bytes, &map);
    failures += control(&bytes, &map);
    let rebuilt = args.trace.as_ref().map(|trace| {
        let (count, map) = rebuild(&bytes, &map, trace);
        failures += count;
        map
    });
    if let Some(out) = &args.out {
        let emitted = mapfile::write(rebuilt.as_ref().unwrap_or(&map), worldgen::runtime::par::Par::new(0));
        match std::fs::write(out, &emitted) {
            Ok(()) => println!("  wrote {} ({} bytes)", out.display(), emitted.len()),
            Err(error) => {
                println!("  cannot write {}: {error}", out.display());
                failures += 1;
            }
        }
    }
    super::common::summarise(failures)
}

/// When the payload will not parse, say how far it got. A payload that stops mid-field means the
/// file on disk is short, which is a capture problem rather than a reader problem.
fn survey(bytes: &[u8], trace: Option<&Path>) -> usize {
    let Ok((version, timestamp, payload)) = mapfile::payload(bytes) else {
        println!("  payload                UNREADABLE");
        return 1;
    };
    let (fields, consumed) = mapfile::parse::scan(&payload);
    println!("  version {version}  timestamp_ms {timestamp}");
    println!("  payload {} bytes, {consumed} parsed as {} fields", payload.len(), fields.len());

    for (number, body) in &fields {
        let Ok(layer) = mapfile::parse::map_data(body) else { continue };
        if *number != 2 {
            continue;
        }
        println!("    map {:10} {:>10} bytes", layer.name, layer.data.len());
        // Even a short file proves the pairing for the layers it did keep.
        if let Some(trace) = trace {
            let file = trace.join("layers").join(format!("{}.bin", layer.name));
            match std::fs::read(&file) {
                Ok(captured) => {
                    diff(&format!("layer {}", layer.name), &layer.data, &captured);
                }
                Err(_) => println!("  layer {:16} not in the capture", layer.name),
            }
        }
    }
    if consumed < payload.len() {
        println!("  short by at least {} bytes", payload.len() - consumed);
    }
    1
}

fn describe(path: &Path, bytes: &[u8], map: &Map) {
    println!("  file    {} ({} bytes)", path.display(), bytes.len());
    println!("  version {}  timestamp_ms {}", map.version, map.timestamp_ms);
    println!(
        "  world   size {}  maps {}  prefabs {}  paths {}",
        map.world.size,
        map.world.maps.len(),
        map.world.prefabs.len(),
        map.world.paths.len()
    );
    for m in &map.world.maps {
        println!("    map {:10} {:>10} bytes", m.name, m.data.len());
    }
    // Named, not just counted: the file holds far fewer paths than the generator produces — only
    // the ones World.AddPath took — so a count alone cannot say which ones a port still owes.
    for p in &map.world.paths {
        println!(
            "    path {:14} {:>5} nodes  width {:<6} splat {:<6} topology {:<6} hierarchy {}",
            p.name,
            p.nodes.len(),
            p.width,
            p.splat,
            p.topology,
            p.hierarchy
        );
    }
    let mut categories: Vec<(&str, usize)> = Vec::new();
    for prefab in &map.world.prefabs {
        match categories.iter_mut().find(|(name, _)| *name == prefab.category) {
            Some((_, count)) => *count += 1,
            None => categories.push((&prefab.category, 1)),
        }
    }
    categories.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
    for (category, count) in categories.iter().take(12) {
        println!("    prefab {count:>5}  {category}");
    }
    if categories.len() > 12 {
        println!("    prefab ...    {} more categories", categories.len() - 12);
    }
}

/// Reports the first differing byte, not just a verdict — an offset says which section drifted.
fn diff(label: &str, want: &[u8], got: &[u8]) -> usize {
    if want == got {
        println!("  {label:22} EXACT ({} bytes)", got.len());
        return 0;
    }
    let at = want.iter().zip(got).position(|(a, b)| a != b);
    match at {
        Some(at) => println!(
            "  {label:22} DIFFERS at byte {at} (want {:#04x}, got {:#04x}); lengths {} vs {}",
            want[at],
            got[at],
            want.len(),
            got.len()
        ),
        None => println!(
            "  {label:22} DIFFERS in length only: {} vs {}",
            want.len(),
            got.len()
        ),
    }
    1
}

fn round_trip(bytes: &[u8], map: &Map) -> usize {
    diff("round trip", bytes, &mapfile::write(map, worldgen::runtime::par::Par::new(0)))
}

/// Make the control fail: perturb one byte of one layer and require the output to move. Without
/// this, a writer that ignored its input entirely would still "pass" the round trip.
fn control(bytes: &[u8], map: &Map) -> usize {
    let mut perturbed = map.clone();
    let Some(layer) = perturbed.world.maps.first_mut() else {
        println!("  control                SKIPPED (no layers)");
        return 1;
    };
    let name = layer.name.clone();
    layer.data[0] ^= 0xFF;

    if mapfile::write(&perturbed, worldgen::runtime::par::Par::new(0)) == bytes {
        println!("  control                FAILED: flipping {name}[0] changed no output byte");
        1
    } else {
        println!("  control                ok (flipping {name}[0] moves the output)");
        0
    }
}
