//! When each filter term is decidable: the boundary after the last stage that can change it.
//!
//! | term | earliest check | final |
//! |---|---|---|
//! | land % | after `GenerateHeight`, within `slack` | end of walk |
//! | biome % (not Jungle) | after `GenerateBiome`, within `slack` | end of walk |
//! | islands | — | end of walk |
//! | counts, monuments, spacing | after the last stage whose `ResourceFolder` holds the prefab | same |
//! | monument biomes | count only, at the placing stage | end of walk |
//!
//! Land and biome keep moving after their generator — erosion and every terrain placement move the
//! land mask, and monument placements paint biome (jungle above all) — so their early
//! check only drops a seed that misses by more than the slack. A prefab placed outside any
//! `ResourceFolder` stage (substations, a bare fragment) waits for the end of the walk.

use crate::pipeline::Record;

use super::catalog;
use super::filter::{Filter, Kind};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode {
    /// Pass resolves the term, fail drops the seed.
    Final,
    /// Fail drops the seed; pass leaves the term open — a necessary condition only.
    Necessary,
    /// Drops the seed only if the value misses the range by more than the slack.
    Bound(f64),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Check {
    pub term: usize,
    /// The boundary: this many stages have run.
    pub at: usize,
    pub mode: Mode,
}

pub fn plan(filter: &Filter, records: &[Record]) -> Vec<Check> {
    let end = records.len();
    let after = |class: &str| records.iter().position(|r| r.class == class).map(|i| i + 1);
    let placed = |fragment: &str| placed_by(records, fragment).map(|i| i + 1);
    let mut checks = Vec::new();
    for (term, t) in filter.terms.iter().enumerate() {
        let mut push = |at: Option<usize>, mode| {
            if let Some(at) = at.filter(|&at| at < end) {
                checks.push(Check { term, at, mode });
            }
        };
        match &t.kind {
            Kind::Land(_) => push(after("GenerateHeight"), Mode::Bound(filter.slack.land)),
            // Jungle monuments paint jungle after GenerateBiome: 0% -> 6.2% on 1000/12345.
            Kind::Biome(channel, _) if catalog::BIOMES[*channel] == "Jungle" => {}
            Kind::Biome(..) => push(after("GenerateBiome"), Mode::Bound(filter.slack.biome)),
            Kind::Islands(_) => {}
            Kind::Count { fragment, .. } => push(placed(fragment), Mode::Final),
            Kind::Monument { fragment, required, blocked, .. } => {
                let biomes = !required.is_empty() || !blocked.is_empty();
                push(placed(fragment), if biomes { Mode::Necessary } else { Mode::Final });
            }
            Kind::Spacing { fragments, .. } => {
                let each: Option<Vec<usize>> = fragments.iter().map(|f| placed(f)).collect();
                push(each.and_then(|at| at.into_iter().max()), Mode::Final);
            }
        }
        checks.push(Check { term, at: end, mode: Mode::Final });
    }
    checks.sort_by_key(|c| (c.at, c.term));
    checks
}

/// The last record whose `ResourceFolder` list holds the folder `fragment` is under.
fn placed_by(records: &[Record], fragment: &str) -> Option<usize> {
    records.iter().rposition(|record| {
        record.fields.get("ResourceFolder").and_then(|v| v.string()).is_some_and(|folders| {
            folders.split(',').map(|f| f.trim().trim_matches('/').to_lowercase()).any(|folder| {
                !folder.is_empty() && (fragment == folder || fragment.starts_with(&format!("{folder}/")))
            })
        })
    })
}

#[cfg(test)]
mod tests;
