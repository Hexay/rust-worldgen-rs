//! Post-generation ops with no game equivalent (RustMaps' class-C settings), applied to the
//! finished world just before it is written. See docs/guides/CUSTOM-POSTPROCESS.md.
//!
//! There is no oracle for any of these, so each op has a stated invariant that [`check`] verifies
//! on its own before/after pair, and the result must load on a stock server
//! (`scripts/verify/serverload.ps1`). `PostOps::default()` is a no-op: [`apply`] returns before
//! touching the map.

pub mod catalog;
pub mod check;
pub mod custom;
pub mod flatten;
pub mod geom;
pub mod ops;
pub mod parse;
pub mod resample;
pub mod thin;

#[cfg(test)]
mod tests;

pub use catalog::Catalog;
pub use ops::{CustomPrefab, Flatten, PostOps, Remove, Resolution, Strength, Thin};

use crate::formats::mapfile::WorldData;

/// One op, in the order [`steps`] runs them.
#[derive(Clone, Copy, Debug)]
pub enum Op<'a> {
    Remove(usize, &'a Remove),
    Thin(usize, &'a Thin),
    Custom(&'a CustomPrefab),
    Flatten(&'a Flatten),
    Heightmap(Resolution),
    Splatmap(Resolution),
}

impl Op<'_> {
    pub fn label(&self) -> String {
        match self {
            Op::Remove(i, r) => format!("remove[{i}] {:?} {}%", r.name, r.percent),
            Op::Thin(i, t) => format!("thin[{i}] {:?} {}% within {} m of {:?}", t.name, t.percent, t.distance, t.around),
            Op::Custom(c) => format!("custom {:?} from {}", c.target, c.map.display()),
            Op::Flatten(f) => format!("flatten {:?} {} m {:?}", f.target, f.distance, f.strength),
            Op::Heightmap(r) => format!("heightmap {r:?}"),
            Op::Splatmap(r) => format!("splatmap {r:?}"),
        }
    }

    /// Distinct per rule, so two rules over the same prefabs pick independently.
    fn stream(&self) -> usize {
        match self {
            Op::Remove(i, _) => *i,
            Op::Thin(i, _) => 1000 + i,
            _ => 0,
        }
    }
}

/// Deletions first, then custom content (so no thinning rule eats it), then terrain, and the
/// resolution change last because every op before it works on the full-resolution grids.
pub fn steps(ops: &PostOps) -> Vec<Op<'_>> {
    let mut steps: Vec<Op> = ops.remove.iter().enumerate().map(|(i, r)| Op::Remove(i, r)).collect();
    steps.extend(ops.thin.iter().enumerate().map(|(i, t)| Op::Thin(i, t)));
    steps.extend(ops.custom.iter().map(Op::Custom));
    steps.extend(ops.flatten.iter().map(Op::Flatten));
    if ops.heightmap != Resolution::Full {
        steps.push(Op::Heightmap(ops.heightmap));
    }
    if ops.splatmap != Resolution::Full {
        steps.push(Op::Splatmap(ops.splatmap));
    }
    steps
}

/// Applies one op and says what it did.
pub fn step(world: &mut WorldData, op: Op, seed: u32, catalog: &Catalog) -> Result<String, String> {
    match op {
        Op::Remove(_, rule) => {
            let selection = thin::select(world, thin::remove_candidates(world, catalog, rule), rule.percent, seed, op.stream());
            thin::apply(world, &selection.removed);
            Ok(format!("{} of {} matches removed", selection.removed.len(), selection.candidates.len()))
        }
        Op::Thin(_, rule) => {
            let anchors = geom::anchors(world, catalog, &rule.around).len();
            let selection = thin::select(world, thin::thin_candidates(world, catalog, rule), rule.percent, seed, op.stream());
            thin::apply(world, &selection.removed);
            Ok(format!("{} of {} matches removed around {anchors} monuments", selection.removed.len(), selection.candidates.len()))
        }
        Op::Custom(rule) => {
            let donor = custom::donor(catalog, rule)?;
            let placed = custom::apply(world, catalog, &donor, &rule.target);
            let mut summary = format!(
                "{} prefabs added around {} monuments ({} per copy)",
                placed.added, placed.targets.len(), donor.members.len()
            );
            if !placed.skipped.is_empty() {
                summary += &format!("; {} skipped (a different variant than the donor's id {})", placed.skipped.len(), donor.anchor.id);
            }
            Ok(summary)
        }
        Op::Flatten(rule) => {
            let (region, moved) = flatten::apply(world, catalog, rule)?;
            let pads: Vec<String> = region.targets.iter().map(|t| format!("{:.1}", t.pad)).collect();
            Ok(format!("{} monuments (pads {}), {} cells in reach, {moved} samples moved",
                region.targets.len(), pads.join(", "), region.cells.len()))
        }
        Op::Heightmap(r) => Ok(match resample::heights(world, r)? {
            Some((from, to)) => format!("{from} -> {to} samples"),
            None => "unchanged".into(),
        }),
        Op::Splatmap(r) => Ok(match resample::splats(world, r)? {
            Some((from, to)) => format!("{from} -> {to} texels"),
            None => "unchanged".into(),
        }),
    }
}

/// The ops file and, when an op matches by name, the catalog from `rules` dirs and `names`.
pub fn load(ops: &std::path::Path, rules: &[&std::path::Path], names: Option<&std::path::Path>) -> Result<(PostOps, Catalog), String> {
    let ops = parse::file(ops)?;
    let catalog = if ops.needs_catalog() { Catalog::load(rules, names)? } else { Catalog::default() };
    Ok((ops, catalog))
}

/// Every op in order; one line per op.
pub fn apply(world: &mut WorldData, ops: &PostOps, catalog: &Catalog) -> Result<Vec<String>, String> {
    let mut report = Vec::new();
    for op in steps(ops) {
        let summary = step(world, op, ops.seed, catalog).map_err(|e| format!("{}: {e}", op.label()))?;
        report.push(format!("{}: {summary}", op.label()));
    }
    Ok(report)
}
