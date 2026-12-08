//! `post` and `post-check`: apply the post-generation ops to a `.map` and check every op's
//! invariant — see `worldgen::postprocess::check`.

use std::path::Path;

use worldgen::formats::mapfile::{self, Map};
use worldgen::postprocess::{self, check, Catalog, PostOps};

use super::args::Args;
use super::common::fail;

pub fn run(args: &Args) -> usize {
    let (input, ops, catalog) = setup(args, "post");
    let out = args.out.as_ref().unwrap_or_else(|| fail("post needs --out OUT.map"));
    let mut world = input.world.clone();
    match postprocess::apply(&mut world, &ops, &catalog) {
        Ok(report) => report.iter().for_each(|line| println!("  {line}")),
        Err(e) => fail(&format!("post: {e}")),
    }
    let map = Map { version: input.version, timestamp_ms: input.timestamp_ms, world };
    let bytes = mapfile::write(&map, worldgen::runtime::par::Par::new(args.threads));
    std::fs::write(out, &bytes).unwrap_or_else(|e| fail(&format!("{}: {e}", out.display())));
    println!("  wrote {} ({} bytes)\n", out.display(), bytes.len());
    report(&input, &map, &ops, &catalog)
}

pub fn check(args: &Args) -> usize {
    let (input, ops, catalog) = setup(args, "post-check");
    let truth = args.truth.as_ref().unwrap_or_else(|| fail("post-check needs --truth OUT.map"));
    report(&input, &read(truth), &ops, &catalog)
}

fn setup(args: &Args, command: &str) -> (Map, PostOps, Catalog) {
    let input = read(args.input.as_deref().unwrap_or_else(|| fail(&format!("{command} needs --input IN.map"))));
    let ops_path = args.post.ops.as_deref().unwrap_or_else(|| fail(&format!("{command} needs --post OPS.json")));
    let rules: Vec<&Path> = args.rules.as_deref().into_iter().collect();
    let (ops, catalog) = postprocess::load(ops_path, &rules, args.post.names())
        .unwrap_or_else(|e| fail(&format!("{command}: {e}")));
    println!("{command}  {} ops, catalog {} prefabs", postprocess::steps(&ops).len(), catalog.len());
    (input, ops, catalog)
}

fn read(path: &Path) -> Map {
    let bytes = std::fs::read(path).unwrap_or_else(|e| fail(&format!("{}: {e}", path.display())));
    mapfile::read(&bytes).unwrap_or_else(|e| fail(&format!("{}: {e}", path.display())))
}

/// One block per op; the failure count is the exit code.
fn report(input: &Map, output: &Map, ops: &PostOps, catalog: &Catalog) -> usize {
    let mut failures = 0;
    if output.version != 10 {
        println!("  FAIL  container version {} (the server wants 10)", output.version);
        failures += 1;
    }
    for verdict in check::run(&input.world, Some(&output.world), ops, catalog) {
        println!("  {}  {}", if verdict.pass() { "PASS" } else { "FAIL" }, verdict.op);
        verdict.notes.iter().for_each(|n| println!("          {n}"));
        verdict.failures.iter().for_each(|f| println!("        ! {f}"));
        failures += verdict.failures.len();
    }
    failures
}
