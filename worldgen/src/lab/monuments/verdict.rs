//! What `replay` counts and prints once the placement has run. Each `*_failures` prints its own
//! findings and returns the count to add.

use std::path::Path;

use worldgen::prefab::monument::MonumentPrefab;
use worldgen::prefab::terrainanchor;
use worldgen::stagekit::monument::{self, placement};

use super::load::{read_placed, StreamCaps};
use super::report::{check_anchors, explain_accept, explain_distance, prefab_ids, short_name};
use super::setup::ScoreStream;
use crate::common::fail;

pub(super) struct Replayed<'a> {
    pub(super) loaded: &'a [&'a MonumentPrefab],
    pub(super) arranged: &'a [usize],
    pub(super) stage: &'a monument::replay::Stage<'a>,
    pub(super) sampler: &'a worldgen::terrain::sample::Sampler<'a>,
    pub(super) outcome: &'a placement::Outcome,
}

pub(super) fn draw_stream_failures(report: &monument::replay::Report, caps: &StreamCaps) -> usize {
    let mut failures = report.total - report.matched;
    if caps.draws_truncated(report.total) {
        println!("  draw stream is at its cap of {} — a prefix, scored as one", report.total);
    } else if report.drawn > report.total {
        println!("  draw stream is complete, so the port overdrew by {}", report.drawn - report.total);
        failures += report.drawn - report.total;
    }
    failures
}

pub(super) fn anchor_failures(
    replayed: &Replayed,
    dump: &Path,
    anchors: &[Vec<terrainanchor::TerrainAnchor>],
    report: &monument::replay::Report,
) -> usize {
    let Replayed { loaded, arranged, stage, sampler, outcome } = *replayed;
    let mut failures = 0;
    // By distinct prefab, not by slot: duplicate elements share an id, so the world dump cannot
    // attribute a placement to one of them and checking each copy would just triple the output.
    let mut seen = std::collections::HashSet::new();
    // Absent is the normal case for a monument capture, which is killed before the world dump — and
    // it must not be fatal, because the score stream below is the stronger check. Point --truth at a full run of the same seed to get both.
    if !dump.exists() {
        println!("  no {} — anchor positions NOT checked, pass --truth", dump.display());
    }
    for (slot, index) in arranged.iter().enumerate().filter(|_| dump.exists()) {
        if !seen.insert(loaded[*index].id) {
            continue;
        }
        let placed = read_placed(dump, loaded[*index].id).unwrap_or_else(|m| fail(&m));
        if placed.is_empty() {
            continue;
        }
        println!("  {}", short_name(&loaded[*index].name));
        failures += check_anchors(&anchors[slot], stage, sampler, report, &outcome.placed, &placed);
    }
    failures
}

pub(super) fn score_stream_failures(
    replayed: &Replayed,
    stream: &ScoreStream,
    prefabs: &[placement::Prefab],
    landmarks: &monument::distanceinfo::Placed,
) -> usize {
    let Replayed { loaded, arranged, stage, sampler, outcome } = *replayed;
    let ScoreStream { recorded, caps, empty_is_data } = stream;
    let mut failures = 0;
    if !recorded.is_empty() || *empty_is_data {
        let scored = crate::scorestream::score(recorded, &outcome.scores, &prefab_ids(loaded, arranged));
        scored.print();
        if let Some((at, _)) = scored.first_bad {
            explain_distance(at, recorded, &outcome.scores, prefabs, landmarks);
            explain_accept(at, recorded, &outcome.scores, prefabs, sampler, &stage.filter);
        }
        failures += scored.total - scored.matched;
        if caps.scores_truncated(scored.total) {
            println!("  score stream is at its cap of {} — a prefix, scored as one", scored.total);
        } else if scored.predicted > scored.total {
            println!("  score stream is complete, so the port scored {} extra", scored.predicted - scored.total);
            failures += scored.predicted - scored.total;
        }
    }
    failures
}

pub(super) fn print_gate_coverage(
    outcome: &placement::Outcome,
    boat: &monument::boatpath::BoatPath,
    loaded: &[&MonumentPrefab],
) {
    if outcome.boat_checks_skipped > 0 {
        println!(
            "  {} candidates reached the Boat path-connect reachability gate with no water map — untested, so the port over-accepts",
            outcome.boat_checks_skipped
        );
    }
    // Printed even at zero rejections: the pair "evaluated N, rejected 0" is a tested gate, and
    // "evaluated 0" is an untested one. They are not distinguishable from the score stream.
    if loaded.iter().any(|p| !p.rules["pathConnects"].is_empty()) {
        println!(
            "  boat gate: {} candidates evaluated, {} rejected",
            boat.evaluated(),
            boat.rejected()
        );
    }
    if outcome.environment_volumes_skipped > 0 {
        println!(
            "  {} candidates reached CheckEnvironmentVolumes(Underground|TrainTunnels) — unported (monuments.json dumps no environmentVolumes), so the port over-accepts",
            outcome.environment_volumes_skipped
        );
    }
    if outcome.gates_skipped > 0 {
        println!("  {} candidates reached an unported rule gate — not tested", outcome.gates_skipped);
    }
}
