//! `worldgen-lab`: investigation, oracle and perf commands. The product commands are `worldgen`.

// Shared with the `worldgen` binary, which reads a different subset of the flags.
#[allow(dead_code)]
#[path = "../cli/args.rs"]
mod args;
#[path = "../cli/entry.rs"]
mod entry;
#[path = "../cli/env.rs"]
mod env;

mod common;
mod cookconvex;
mod cost;
mod erosion;
mod erosion_diff;
mod heights;
mod layers;
mod mapfile;
mod mem;
mod monuments;
mod normals;
mod oracle;
mod placements;
mod post;
mod reuse;
mod rivers;
mod samplers;
mod scorestream;
mod stage;
mod traceinfo;
mod walkreplay;

fn main() {
    entry::run(&args::lab_usage(), |command, args| {
        Some(match command {
            "layers" => layers::run(args),
            "mapfile" => mapfile::run(args),
            "cost" => cost::run(args),
            "mem" => mem::run(args),
            "erosion" => erosion::run(args),
            "rivers" => rivers::run(args),
            "stage" => stage::run(args),
            "normals" => samplers::normals(args),
            "heights" => samplers::heights(args),
            "walk" => samplers::walk(args),
            "replay" => monuments::replay(args),
            "gjk" => samplers::gjk_probe(args),
            "raycast" => samplers::raycast_probe(args),
            "placements" => placements::run(args),
            "trace" => traceinfo::run(args),
            "cook-convex" => cookconvex::run(args),
            "reuse" => reuse::run(args),
            "post" => post::run(args),
            "post-check" => post::check(args),
            _ => return None,
        })
    })
}
