use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use crate::unity::gjk::Obb;
use crate::formats::json::{self, Value};

use super::parse::{quaternion, vec3};
use super::{Collider, Scene, Volume};

/// One `EnvironmentManager.Check` the game performed, and its answer.
#[allow(dead_code)] // parsed whole as the cross-check oracle; only seq/order are consumed today
#[derive(Clone, Debug)]
pub struct Check {
    pub(crate) seq: i64,
    pub(crate) order: i64,
    pub(crate) stage: String,
    pub(crate) kind: String,
    pub(crate) obb: Obb,
    pub(crate) type_mask: i32,
    pub(crate) result: bool,
}

/// One delta record: the volumes that appeared between the previous record and this one.
pub struct Delta {
    pub(crate) seq: i64,
    pub(crate) order: i64,
    /// `"in"`, `"out"` or `"check"` — the moment the probe forced the snapshot.
    pub(crate) phase: String,
    pub(crate) added: Vec<Volume>,
}

/// The whole dump: every delta record in sequence order, and every logged call.
///
/// Kept as deltas rather than materialised per sequence point because the set only grows —
/// `scene_at` replays the prefix, which is linear in the volumes rather than quadratic in them.
pub struct Dump {
    /// In ascending `seq`.
    pub(crate) deltas: Vec<Delta>,
    pub(crate) checks: Vec<Check>,
}

impl Dump {
    pub(crate) fn read(path: &Path) -> Result<Dump, String> {
        let volumes = read_json(&path.join("env_volumes.json"))?;
        let checks = read_json(&path.join("env_volume_checks.json"))?;
        Dump::parse(&volumes, &checks)
    }

    /// The deltas alone. `env_volume_checks.json` is 187 MB in a `-Full` capture and is the
    /// cross-check for this module, never an input to a stage — a stage that read it would be
    /// scoring the game's answers against themselves.
    ///
    /// `Ok(None)` when the trace has no `env_volumes.json`, which a caller must treat as *untested*
    /// rather than as an empty scene: an empty scene never rejects.
    pub fn read_volumes(path: &Path) -> Result<Option<Dump>, String> {
        let file = path.join("env_volumes.json");
        if !file.exists() {
            return Ok(None);
        }
        Dump::parse(&read_json(&file)?, &Value::Array(Vec::new())).map(Some)
    }

    /// [`Self::read_volumes`], memoised on the directory.
    ///
    /// Thirty-odd stages in one `chain` walk ask the same trace for the same scene, and a dump in
    /// `traces/` never changes — nothing in this repo writes there. Shared rather than cloned
    /// because the answer is thousands of volumes and the point is to stop paying for them.
    pub(crate) fn shared_volumes(path: &Path) -> Result<Option<Arc<Dump>>, String> {
        static MEMO: OnceLock<Mutex<Vec<(PathBuf, Option<Arc<Dump>>)>>> = OnceLock::new();
        let memo = MEMO.get_or_init(|| Mutex::new(Vec::new()));
        if let Some(hit) = memo.lock().ok().and_then(|memo| {
            memo.iter().find(|(key, _)| key == path).map(|(_, dump)| dump.clone())
        }) {
            return Ok(hit);
        }
        let dump = Dump::read_volumes(path)?.map(Arc::new);
        if let Ok(mut memo) = memo.lock() {
            memo.push((path.to_path_buf(), dump.clone()));
        }
        Ok(dump)
    }

    pub(crate) fn parse(volumes: &Value, checks: &Value) -> Result<Dump, String> {
        let mut deltas = Vec::new();
        for record in volumes.array() {
            let seq = record.get("seq").and_then(Value::i64).ok_or("env_volumes: record has no seq")?;
            let mut added = Vec::new();
            for entry in record.get("added").map(Value::array).unwrap_or(&[]) {
                added.push(volume(entry)?);
            }
            let removed = record.get("removed").map(Value::array).unwrap_or(&[]).len();
            if removed > 0 {
                return Err(format!(
                    "env_volumes: {removed} volume(s) destroyed at seq {seq}; the delta encoding \
                     assumes the set only grows and the port would over-report overlaps"
                ));
            }
            deltas.push(Delta {
                seq,
                order: record.get("order").and_then(Value::i64).unwrap_or(-1),
                phase: record.get("phase").and_then(Value::string).unwrap_or("").to_string(),
                added,
            });
        }
        deltas.sort_by_key(|delta| delta.seq);

        let mut parsed = Vec::new();
        for record in checks.array() {
            if record.get("kind").and_then(Value::string) != Some("EnvironmentManager.Check") {
                continue;
            }
            parsed.push(check(record)?);
        }
        Ok(Dump { deltas, checks: parsed })
    }

    /// The volume set as it stood at `seq` — every delta with a strictly smaller sequence number.
    ///
    /// Strictly smaller, not `<=`: a check and the snapshot forced ahead of it get consecutive
    /// numbers, and the snapshot always takes the lower one.
    pub(crate) fn scene_at(&self, seq: i64) -> Scene {
        let mut scene = Scene::default();
        for delta in &self.deltas {
            if delta.seq >= seq {
                break;
            }
            scene.volumes.extend(delta.added.iter().cloned());
        }
        scene
    }

    /// The volume set as the stage at `order` found it — everything spawned at an earlier order,
    /// plus the `-in` snapshot taken at this one, and nothing the stage itself went on to add.
    ///
    /// A stage that spawns volume-bearing prefabs of its own would need the set to grow *inside*
    /// its own site loop, which this cannot express; [`Dump::grows_during`] says whether that
    /// happened, so the caller can refuse rather than score against a stale scene.
    pub fn scene_before_order(&self, order: i64) -> Scene {
        let mut scene = Scene::default();
        for delta in &self.deltas {
            if delta.order > order || (delta.order == order && delta.phase != "in") {
                break;
            }
            scene.volumes.extend(delta.added.iter().cloned());
        }
        scene
    }

    /// The volume set as the stage's **last** logged check saw it, for a stage that queries the
    /// scene both before and after spawning volumes of its own.
    ///
    /// `GenerateDungeonGrid` is the case: its descent runs against the scene as it found it, then
    /// its link chains spawn 395 volumes at size 4500, and only then does the rail-replacement
    /// filter query again. One scene per stage cannot express that, and taking the earlier one
    /// there turns rejections into acceptances.
    pub(crate) fn scene_at_last_check(&self, order: i64) -> Option<Scene> {
        let last = self.checks.iter().filter(|c| c.order == order).map(|c| c.seq).max()?;
        Some(self.scene_at(last))
    }

    /// Volumes that appeared *while* the stage at `order` was running.
    pub fn grows_during(&self, order: i64) -> usize {
        self.deltas
            .iter()
            .filter(|d| d.order == order && d.phase != "in")
            .map(|d| d.added.len())
            .sum()
    }
}

fn read_json(path: &Path) -> Result<Value, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    json::parse(&text)
}

fn volume(entry: &Value) -> Result<Volume, String> {
    let name = entry.get("name").and_then(Value::string).unwrap_or("<unnamed>").to_string();
    let collider_entry = entry.get("collider");
    let kind = collider_entry
        .and_then(|c| c.get("kind"))
        .and_then(Value::string)
        .unwrap_or("<none>")
        .to_string();
    // `Some(Value::Null)` when the GameObject has no collider — an absent key and a null value are
    // different shapes in the dump and only the latter reaches here.
    let collider_entry = collider_entry.filter(|c| c.get("kind").is_some());
    let collider = match (kind.as_str(), collider_entry) {
        ("BoxCollider", Some(c)) => {
            Collider::Box { center: vec3(c, "center")?, size: vec3(c, "size")? }
        }
        _ => Collider::Unsupported,
    };
    let bounds = match collider_entry {
        Some(c) => Some((vec3(c, "boundsCenter")?, vec3(c, "boundsExtents")?)),
        None => None,
    };

    Ok(Volume {
        name,
        type_flags: entry
            .get("typeValue")
            .and_then(Value::i64)
            .ok_or("env_volumes: volume has no typeValue")? as i32,
        position: vec3(entry, "position")?,
        rotation: quaternion(entry, "rotation")?,
        lossy_scale: vec3(entry, "lossyScale")?,
        layer: entry.get("layer").and_then(Value::i64).unwrap_or(-1) as i32,
        bounds,
        active: boolean(entry, "activeInHierarchy").unwrap_or(true),
        collider,
        collider_kind: kind,
    })
}

fn check(entry: &Value) -> Result<Check, String> {
    Ok(Check {
        seq: entry.get("seq").and_then(Value::i64).ok_or("env_volume_checks: record has no seq")?,
        order: entry.get("order").and_then(Value::i64).unwrap_or(-1),
        stage: entry.get("stage").and_then(Value::string).unwrap_or("").to_string(),
        kind: entry.get("kind").and_then(Value::string).unwrap_or("").to_string(),
        // The three arguments OverlapBoxNonAlloc received, verbatim: re-deriving them from
        // (pos, rot, scale, Center, Size) would fold an OBB-construction bug into the overlap score.
        obb: Obb::from_parts(
            vec3(entry, "position")?,
            vec3(entry, "extents")?,
            quaternion(entry, "rotation")?,
        ),
        type_mask: entry
            .get("typeValue")
            .and_then(Value::i64)
            .ok_or("env_volume_checks: record has no typeValue")? as i32,
        result: boolean(entry, "result").ok_or("env_volume_checks: record has no result")?,
    })
}

/// `json::Value` keeps `Bool` out of `i64()` on purpose, so booleans are read by their own match.
fn boolean(entry: &Value, key: &str) -> Option<bool> {
    match entry.get(key) {
        Some(Value::Bool(value)) => Some(*value),
        _ => None,
    }
}
