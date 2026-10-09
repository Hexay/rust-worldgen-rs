//! The three commands that score a sampler against the probe's recorded pairs, plus the walk
//! replay. All four want the same setup, so they differ only in what they read and score.

use crate::{heights, normals, oracle, walkreplay};

use super::args::Args;
use super::common::{fail, load_context, load_native};

const LAYOUT_STAGE: &str = "GenerateRiverLayout";

/// Scores `get_height` against the probe's recorded pairs (`MAPX_HEIGHT_TRACE`).
pub fn heights(args: &Args) -> usize {
    println!("heights  size {}", args.size);
    let context = load_context(args, LAYOUT_STAGE);
    let sampler = context.sampler(args.slerp, args.wide_normals);

    let path = args.truth.clone().unwrap_or_else(|| fail("heights needs --truth heights.bin"));
    let pairs = heights::read_pairs(&path).unwrap_or_else(|message| fail(&message));
    heights::score(&sampler, &pairs)
}

/// Replays every river walk against the height trace's position stream — see `walkreplay`.
pub fn walk(args: &Args) -> usize {
    println!("walk  size {}", args.size);
    let context = load_context(args, LAYOUT_STAGE);
    let native = load_native(args);
    // SAFETY: as `worldgen`'s `terrain_carve::simplex_unsigned`, which is `pub(crate)` in a
    // `pub(crate)` module and so not callable from this binary.
    let noise = |x: f32| unsafe { (native.simplex1d)(x) } * 0.5 + 1.0;
    let sampler = context.sampler(args.slerp, args.wide_normals);

    let path = args.truth.clone().unwrap_or_else(|| fail("walk needs --truth heights.bin"));
    let pairs = heights::read_pairs(&path).unwrap_or_else(|message| fail(&message));
    walkreplay::replay(&sampler, &noise, &pairs)
}

/// Scores `get_normal` against the probe's recorded pairs — the layout stages' `acos` command.
pub fn normals(args: &Args) -> usize {
    println!("normals  size {}", args.size);
    let context = load_context(args, LAYOUT_STAGE);
    let sampler = context.sampler(args.slerp, args.wide_normals);

    let path = args.truth.clone().unwrap_or_else(|| fail("normals needs --truth normals.bin"));
    let pairs = normals::read_pairs(&path).unwrap_or_else(|message| fail(&message));

    if args.report > 0 {
        normals::report(&sampler, &pairs, args.report);
    }
    normals::attribute(&sampler, &pairs);
    normals::calibrate(&sampler, &pairs)
}

/// Poses designed OBB pairs for `MAPX_GJK_TRACE`, or scores the game's answers — see
/// `oracle::boxes`. Needs no world: the boxes are constructed, not sampled.
pub fn gjk_probe(args: &Args) -> usize {
    if let Some(out) = &args.out {
        let count = oracle::boxes::write_inputs(out).unwrap_or_else(|message| fail(&message));
        println!("  wrote {count} designed OBB pairs to {}", out.display());
        return 0;
    }
    let inputs = args.input.clone().unwrap_or_else(|| fail("gjk needs --input or --out"));
    let answers = args.truth.clone().unwrap_or_else(|| fail("gjk needs --truth gjk-out.bin"));
    oracle::boxes::score(&inputs, &answers).unwrap_or_else(|message| fail(&message))
}

/// Writes or scores the `MAPX_RAYCAST_TRACE` oracle; exits with the cast count that disagrees.
pub fn raycast_probe(args: &Args) -> usize {
    use worldgen::oracle::rays;
    if let Some(out) = &args.out {
        let procobj = args.trace.clone().unwrap_or_else(|| fail("raycast --out needs --trace <procobj trace>"));
        let (meshes, casts) = rays::write_inputs(out, &procobj).unwrap_or_else(|message| fail(&message));
        println!("  wrote {casts} casts over {meshes} meshes to {}", out.display());
        return 0;
    }
    let inputs = args.input.clone().unwrap_or_else(|| fail("raycast needs --input or --out"));
    let answers = args.truth.clone().unwrap_or_else(|| fail("raycast needs --truth ray-out.bin"));
    let (tallies, _) = rays::score(&inputs, &answers).unwrap_or_else(|message| fail(&message));
    tallies.iter().map(|t| t.hit_miss + t.distance_off + t.point_off).sum()
}
