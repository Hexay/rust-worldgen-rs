//! Trace and snapshot loading for `worldgen-lab replay`.

use std::path::{Path, PathBuf};

use worldgen::formats::json::{self, Value};
use worldgen::stagekit::monument::{self, placement};
use worldgen::{prefab::spawnfilter, prefab::terrainanchor};

use crate::common::fail;

/// One entry per element of the folder's loaded array, as an index into `loaded`.
///
/// The dump records each prefab id once with the multiplicity beside it, so this is normally just
/// an expansion. Traces captured before that count existed fall back to solving the total from the
/// RNG stream — `Shuffle` draws exactly twice per element, so the seed it leaves pins the count —
/// which only reconstructs the array when the folder holds a single distinct prefab.
pub(super) fn element_slots(
    loaded: &[&worldgen::prefab::monument::MonumentPrefab],
    seed: u32,
    first: Option<u32>,
) -> Vec<usize> {
    if loaded.iter().all(|p| p.count.is_some()) {
        return loaded
            .iter()
            .enumerate()
            .flat_map(|(i, p)| std::iter::repeat_n(i, p.count.unwrap()))
            .collect();
    }

    let expected = |elements: usize| {
        let mut state = seed;
        for _ in 0..elements {
            worldgen::math::seed::range_i32(&mut state, 0, elements as i32);
            worldgen::math::seed::range_i32(&mut state, 0, elements as i32);
        }
        state
    };
    let solved = first.and_then(|first| (1..=64).find(|n| expected(*n) == first));
    match solved {
        Some(n) if n == loaded.len() => (0..n).collect(),
        Some(n) if loaded.len() == 1 => {
            println!("  monuments.json predates the element count; the stream says {n} copies");
            vec![0; n]
        }
        Some(n) => fail(&format!(
            "the stream says {n} elements but the dump lists {} distinct prefabs and no counts — \
             re-capture with MAPX_MONUMENT_DUMP=1",
            loaded.len()
        )),
        None => (0..loaded.len()).collect(),
    }
}

/// Both streams are written per stage order. The unsuffixed name is what single-stage captures
/// produced before the probe could record several in one run.
pub(super) fn draw_stream(trace: &Path, order: u32) -> PathBuf {
    let per_order = trace.join(format!("monument-draws-{order:03}.bin"));
    if per_order.exists() { per_order } else { trace.join("monument-draws.bin") }
}

pub(super) fn score_stream(trace: &Path, order: u32) -> PathBuf {
    let per_order = trace.join(format!("monument-scores-{order:03}.bin"));
    if per_order.exists() { per_order } else { trace.join("monument-scores.bin") }
}

/// The probe's per-stage record caps (`-MonumentLimit`), from the capture's server log beside the
/// trace. A stream exactly at its cap is a prefix of the stage; any shorter one is the whole stage,
/// so a port that runs past it overdrew. `None` when the log is absent: the caller must then treat
/// every stream as complete, the strict reading.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct StreamCaps {
    pub draws: Option<usize>,
    pub scores: Option<usize>,
    /// `MonumentScoreTrace` found its anchors, so an empty score stream is the stage's answer.
    pub score_patch_bound: bool,
}

impl StreamCaps {
    pub fn draws_truncated(&self, len: usize) -> bool {
        self.draws.is_some_and(|cap| len >= cap)
    }

    pub fn scores_truncated(&self, len: usize) -> bool {
        self.scores.is_some_and(|cap| len >= cap)
    }
}

pub(super) fn stream_caps(trace: &Path) -> StreamCaps {
    let Some(name) = trace.file_name() else { return StreamCaps::default() };
    let log = trace.with_file_name(format!("{}-server.log", name.to_string_lossy()));
    let Ok(text) = std::fs::read_to_string(&log) else {
        println!("  no {} — stream caps unknown, both streams read as complete", log.display());
        return StreamCaps::default();
    };
    // `[mapx] monument trace: up to 200000 draws per stage …` / `monument score: up to N candidates …`
    let cap = |prefix: &str, unit: &str| {
        text.lines().find_map(|line| {
            let rest = line.split_once(prefix)?.1.strip_prefix("up to ")?;
            let (count, tail) = rest.split_once(' ')?;
            tail.starts_with(unit).then(|| count.parse().ok()).flatten()
        })
    };
    StreamCaps {
        draws: cap("monument trace: ", "draws"),
        scores: cap("monument score: ", "candidates"),
        score_patch_bound: text.contains("monument score: gate at score local"),
    }
}

/// Cross-stage state: every monument placed by every earlier stage is scored against.
pub(super) fn read_landmarks(snapshot: &Path) -> monument::distanceinfo::Placed {
    let landmarks = snapshot.join("landmarks.json");
    if !landmarks.exists() {
        println!("  no landmarks.json in the snapshot — Path.Monuments assumed empty");
        return Default::default();
    }
    let placed = worldgen::stagekit::monument::landmarks::read(&landmarks).unwrap_or_else(|m| fail(&m));
    println!(
        "  {} placed monuments and {} dungeon entrances in scope",
        placed.monuments.len(),
        placed.dungeon_entrances.len()
    );
    placed
}

/// The instance settings and the arranged prefab array the attempt loop runs over. This is what
/// tests `GetDistanceInfo`, the score and `CheckPlacement`: the draw stream stops at the decor
/// components, and the world dump only sees survivors.
///
/// Both halves come from [`worldgen::stagekit::monument::stage`], which is also what a *chained* run builds
/// from. They have to be the same reading: if the replay scored one `placement::Prefab` and the
/// chain placed from another, a green score stream would say nothing about the emitted map. All
/// this adds is the CLI's `fail`-on-error convention and the record-versus-fields unwrapping.
pub(super) fn build_placement(
    stage: &Value,
    size: u32,
    loaded: &[&worldgen::prefab::monument::MonumentPrefab],
    arranged: &[usize],
    anchors: &[Vec<terrainanchor::TerrainAnchor>],
) -> (placement::Instance, Vec<placement::Prefab>) {
    let fields = stage.get("fields").cloned().unwrap_or(Value::Null);
    (
        monument::stage::instance(&fields, size).unwrap_or_else(|m| fail(&m)),
        monument::stage::prefabs(loaded, arranged, anchors).unwrap_or_else(|m| fail(&m)),
    )
}

/// The world dump's positions for one prefab id.
pub(super) fn read_placed(path: &Path, id: u32) -> Result<Vec<[f32; 3]>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let root = json::parse(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(root
        .array()
        .iter()
        .filter(|entry| entry.get("id").and_then(Value::i64) == Some(id as i64))
        .filter_map(|entry| entry.get("position").and_then(Value::vec3))
        .collect())
}

pub(super) fn read_stage(path: &Path, order: u32) -> Result<Value, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    text.lines()
        .filter_map(|line| json::parse(line).ok())
        .find(|value| value.get("order").and_then(Value::i64) == Some(order as i64))
        .ok_or(format!("{}: no stage at order {order}", path.display()))
}

pub(super) fn read_filter(stage: &Value) -> Result<spawnfilter::SpawnFilter, String> {
    spawnfilter::read(stage.path("fields.Filter"))
}

/// The `-in` boundary, following a `same-as.txt` pointer to the previous stage's output.
///
/// `MAPX_SNAPSHOT_DEDUP=1` writes that pointer instead of bytes identical to the previous output,
/// and the `-Full` profile sets it — so under DEDUP the `-in` directory holds no `height.bin` at
/// all and testing for one reports every boundary as absent. Same rule as
/// `formats::snapshots::follow_alias`.
pub(super) fn snapshot_in(trace: &Path, order: u32) -> Option<PathBuf> {
    let root = trace.join("snapshots");
    let dir = root.join(format!("{order:03}-PlaceMonuments-in"));
    let resolved = match std::fs::read_to_string(dir.join("same-as.txt")) {
        Ok(target) if !target.trim().is_empty() => root.join(target.trim()),
        _ => dir,
    };
    resolved.join("height.bin").exists().then_some(resolved)
}
