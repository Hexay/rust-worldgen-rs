//! What `replay` resolves before the placement runs: the folder's prefabs, the element slots, the
//! recorded score stream and the environment scene.

use std::path::Path;

use worldgen::prefab::envvolume::Scene;
use worldgen::prefab::monument::MonumentPrefab;
use worldgen::stagekit::monument::stream::Draw;

use super::load::{element_slots, score_stream, stream_caps, StreamCaps};
use crate::common::fail;

/// The prefabs of each named folder, concatenated, and the indices each folder contributed.
pub(super) fn prefabs_in_folders<'a>(
    all: &'a [MonumentPrefab],
    names: &[&str],
) -> (Vec<&'a MonumentPrefab>, Vec<Vec<usize>>) {
    let mut loaded: Vec<&MonumentPrefab> = Vec::new();
    let mut per_folder: Vec<Vec<usize>> = Vec::new();
    for name in names {
        let start = loaded.len();
        loaded.extend(all.iter().filter(|p| p.folder.replace('\\', "/").ends_with(*name)));
        if loaded.len() == start {
            fail(&format!("monuments.json has no prefab in {name:?}"));
        }
        per_folder.push((start..loaded.len()).collect());
    }
    (loaded, per_folder)
}

// Shuffled per folder, so the per-folder split has to survive into `arrange`. The single-folder
// path keeps `element_slots`' RNG fallback for captures that predate the element count; with
// several folders that solve is ambiguous, so those require the count and say so.
pub(super) fn element_slots_per_folder(
    loaded: &[&MonumentPrefab],
    per_folder: &[Vec<usize>],
    seed: u32,
    draws: &[Draw],
    folder: &str,
) -> Vec<Vec<usize>> {
    if per_folder.len() == 1 {
        vec![element_slots(loaded, seed, draws.first().map(|d| d.before))]
    } else {
        per_folder
            .iter()
            .map(|indices| {
                indices
                    .iter()
                    .flat_map(|i| {
                        let count = loaded[*i].count.unwrap_or_else(|| {
                            fail(&format!(
                                "{}: {folder} loads {} folders and monuments.json predates the \
                                 element count, which cannot be solved from the stream for more \
                                 than one folder — re-capture",
                                loaded[*i].name,
                                per_folder.len()
                            ))
                        });
                        std::iter::repeat_n(*i, count)
                    })
                    .collect()
            })
            .collect()
    }
}

pub(super) struct ScoreStream {
    pub(super) recorded: Vec<crate::scorestream::Record>,
    pub(super) caps: StreamCaps,
    /// The stream exists, is empty, and the score patch bound: "no candidate scored" is the data.
    pub(super) empty_is_data: bool,
}

pub(super) fn read_score_stream_and_print_presence(trace: &Path, order: u32) -> ScoreStream {
    let scores = score_stream(trace, order);
    let recorded = if scores.exists() {
        crate::scorestream::read(&scores).unwrap_or_else(|m| fail(&m))
    } else {
        Vec::new()
    };
    let caps = stream_caps(trace);
    // A zero-byte stream is also what an unbound transpiler leaves (PROBE-RUNBOOK §D), so it is a
    // claim of "no candidate scored" only when the server log shows the patch bound.
    let empty_is_data = scores.exists() && recorded.is_empty() && caps.score_patch_bound;
    if empty_is_data {
        println!("  score stream is empty and the score patch bound — the stage scored no candidate");
    }
    // Marked, not merely mentioned: without the score stream the gates, the distances and the
    // rotations are all untested, and only the draw stream is checked — which the blame table
    // must show as a SKIP rather than a green row. verify.ps1 matches this string.
    if recorded.is_empty() && !empty_is_data {
        println!("  no score data — no monument-scores for order {order}, re-capture with MAPX_MONUMENT_SCORE=N");
    }
    ScoreStream { recorded, caps, empty_is_data }
}

// The scene as the stage found it. Absent is not empty: an empty scene never rejects, so a
// trace without env_volumes.json has to read as untested, which `World::default()` makes it.
pub(super) fn read_scene_before_order_and_print(trace: &Path, order: u32) -> Option<Scene> {
    let volumes = worldgen::prefab::envvolume::Dump::read_volumes(trace).unwrap_or_else(|m| fail(&m));
    let scene = volumes.as_ref().map(|dump| dump.scene_before_order(i64::from(order)));
    if let (Some(dump), Some(scene)) = (&volumes, &scene) {
        let grows = dump.grows_during(i64::from(order));
        println!(
            "  {} environment volumes before order {order}{}",
            scene.volumes.len(),
            if grows > 0 {
                format!(", {grows} more appear DURING it — the scene below is stale")
            } else {
                String::new()
            }
        );
    } else {
        println!("  no env_volumes.json — CheckEnvironmentVolumes is untested, the port over-accepts");
    }
    scene
}
