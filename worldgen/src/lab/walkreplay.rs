//! Diffing the river walk against the game one step at a time.
//!
//! `GenerateRiverLayout` calls `GetHeight` exactly once at each walk start and once per step, so
//! the probe's `heights.bin` is the walk's own position stream — raw, in scan order, and untouched
//! by Smoothen or Resample. That makes it the oracle `paths.json` could never be (see
//! docs/guides/BIT-EXACT-METHOD.md §3): a divergence lands on a step index instead of on a resampled node.
//!
//! A start is marked by `y == 0`, which is how the stage seeds `position` before the first
//! `GetHeight` and is otherwise unreachable — every later `y` comes out of the sink lerp.

use worldgen::oracle::bits::Same;
use worldgen::terrain::sample::Sampler;
use worldgen::stages::river;
use worldgen::math::ulp;
use worldgen::unity::Vec3;

pub struct Walk {
    pub start: Vec3,
    pub positions: Vec<Vec3>,
}

/// Splits the height trace into per-candidate walks.
pub fn split(pairs: &[(Vec3, f32)]) -> Vec<Walk> {
    let mut walks: Vec<Walk> = Vec::new();
    // `y == 0` alone over-triggers: a sinking walk can land on exactly zero. Scan starts are also
    // on the stage's 5 m grid, which no mid-walk position (4 m steps off a unit heading) ever is.
    let is_start = |p: &Vec3| p.y == 0.0 && p.x % 5.0 == 0.0 && p.z % 5.0 == 0.0;
    for (position, _) in pairs {
        if is_start(position) {
            walks.push(Walk { start: *position, positions: vec![*position] });
        } else if let Some(current) = walks.last_mut() {
            current.positions.push(*position);
        }
    }
    walks
}

pub fn replay(sampler: &Sampler, noise: &dyn Fn(f32) -> f32, pairs: &[(Vec3, f32)]) -> usize {
    let walks = split(pairs);
    let total: usize = walks.iter().map(|w| w.positions.len()).sum();
    println!(
        "  {} candidate walks, {total} steps ({} records unassigned)",
        walks.len(),
        pairs.len() - total
    );

    let mut diverged = 0usize;
    let mut first_step_hist: std::collections::BTreeMap<usize, usize> = Default::default();
    let mut component_hist: std::collections::BTreeMap<(char, i64), usize> = Default::default();
    let mut earliest: Vec<(usize, usize)> = Vec::new();

    for (index, walk) in walks.iter().enumerate() {
        // The real run rejects some candidates on spacing against rivers already kept, which ends
        // their trace after one record. Replaying with no kept rivers cannot reproduce that, so a
        // one-record game walk carries no information about ours.
        if walk.positions.len() <= 1 {
            continue;
        }
        let ours = river::layout::walk_positions(sampler, noise, walk.start);
        let common = ours.len().min(walk.positions.len());
        let first = (0..common).find(|i| ours[*i] != walk.positions[*i]);

        match first {
            None if ours.len() == walk.positions.len() => {}
            _ => {
                diverged += 1;
                let step = first.unwrap_or(common);
                *first_step_hist.entry(step).or_default() += 1;
                earliest.push((step, index));
                if let Some(step) = first {
                    let (a, b) = (ours[step], walk.positions[step]);
                    let gaps = [
                        ('x', ulp::gap(a.x, b.x)),
                        ('y', ulp::gap(a.y, b.y)),
                        ('z', ulp::gap(a.z, b.z)),
                    ];
                    for (name, gap) in gaps {
                        if gap != 0 {
                            *component_hist.entry((name, gap.clamp(-3, 3))).or_default() += 1;
                        }
                    }
                }
            }
        }
    }

    earliest.sort();
    for (_, index) in earliest.iter().take(6) {
        let walk = &walks[*index];
        let ours = river::layout::walk_positions(sampler, noise, walk.start);
        let common = ours.len().min(walk.positions.len());
        let first = (0..common).find(|i| ours[*i] != walk.positions[*i]);
        report(*index, walk, &ours, first, common);
    }
    println!("  component and signed ulp gap at first divergence:");
    for ((name, gap), count) in &component_hist {
        println!("    {name} {gap:>+3}  {count:>6}");
    }

    solve(sampler, noise, pairs);

    let walked = walks.iter().filter(|w| w.positions.len() > 1).count();
    println!("  {diverged} / {walked} multi-step walks diverge");
    if !first_step_hist.is_empty() {
        println!("  first divergent step, by step index:");
        for (step, count) in first_step_hist.iter().take(20) {
            println!("    step {step:<6} {count:>6}");
        }
    }
    diverged
}

/// How far off the step direction must have been, in ulps, to produce the game's position.
///
/// At the first miss the previous position is known exact, so `p + d * 4` has exactly one unknown.
/// Sweeping `d` in ulps and asking which values land on the game's answer measures the direction
/// error directly, which the blame table cannot: a 1-ulp miss means the sum sat on a rounding tie,
/// where a nudge to *any* upstream value flips it and every row scores the same.
pub fn solve(sampler: &Sampler, noise: &dyn Fn(f32) -> f32, pairs: &[(Vec3, f32)]) {
    const REACH: i32 = 64;
    let mut needed: std::collections::BTreeMap<i64, usize> = Default::default();
    let mut unreachable = 0usize;

    for walk in split(pairs).iter().filter(|w| w.positions.len() > 1) {
        let ours = river::layout::walk_steps(sampler, noise, walk.start);
        let common = ours.len().min(walk.positions.len());
        let Some(step) = (0..common).find(|i| ours[*i].0 != walk.positions[*i]) else { continue };
        if step == 0 {
            continue;
        }
        let previous = ours[step - 1].0;
        let (direction, want) = (ours[step].1, walk.positions[step]);

        for (from, to, want, base) in [
            (direction.x, ours[step].0.x, want.x, previous.x),
            (direction.y, ours[step].0.z, want.z, previous.z),
        ] {
            if to.same(want) {
                continue;
            }
            // Smallest displacement first: the interval of directions that round to `want` is
            // wide, and scanning from -REACH would report its far edge as if it were the answer.
            let by_magnitude = (1..=REACH).flat_map(|k| [k, -k]);
            match by_magnitude.into_iter().find(|k| (base + ulp::nudge(from, *k) * 4.0).same(want)) {
                Some(k) => *needed.entry(k as i64).or_default() += 1,
                None => unreachable += 1,
            }
        }
    }

    println!("  step-direction ulps needed to reach the game's position:");
    for (ulps, count) in &needed {
        println!("    {ulps:>+4}  {count:>6}");
    }
    println!("    unreachable within +-{REACH} ulp: {unreachable}");
}

fn report(index: usize, walk: &Walk, ours: &[Vec3], first: Option<usize>, common: usize) {
    println!(
        "  walk {index} from ({}, {})  ours {} steps, game {}",
        walk.start.x,
        walk.start.z,
        ours.len(),
        walk.positions.len()
    );
    let Some(step) = first else {
        println!("    positions agree for all {common}; only the length differs");
        return;
    };
    let (a, b) = (ours[step], walk.positions[step]);
    println!(
        "    step {step}  ours ({}, {}, {})\n              game ({}, {}, {})",
        a.x, a.y, a.z, b.x, b.y, b.z
    );
    println!(
        "    ulp gap  x {:>4}  y {:>4}  z {:>4}",
        ulp::gap(a.x, b.x),
        ulp::gap(a.y, b.y),
        ulp::gap(a.z, b.z)
    );
}
