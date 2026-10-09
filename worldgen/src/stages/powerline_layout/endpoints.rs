//! Monuments and their `Power` connect points.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::formats::json::{self, Value};
use crate::unity::quat::{quat, scale, Quat};
use crate::stagekit::StageCtx;
use crate::unity::{v3, Vec3};

struct Monument {
    name: String,
    position: Vec3,
    rotation: Quat,
    scale: Vec3,
}

impl Monument {
    /// `TerrainPathConnect.transform.position` — the prefab root's TRS applied to the child's local
    /// position. Only the cell it lands in survives, and `FindClosestWalkable` then moves it again,
    /// so this is well clear of the rounding that would otherwise need Unity's native matrix.
    fn world(&self, local: Vec3) -> Vec3 {
        let rotated = self.rotation.rotate(scale(self.scale, local));
        v3(
            self.position.x + rotated.x,
            self.position.y + rotated.y,
            self.position.z + rotated.z,
        )
    }
}

/// Every `Power` connect as `(index into Path.Monuments, world position)`, in monument order and
/// `GetComponentsInChildren` order within one.
///
/// Trace-free, the list is [`crate::stagekit::monument::connects::read`]'s: `Path.Monuments` includes the child
/// `MonumentInfo`s a spawn registers, interleaved in spawn order, and a root-only list shifts every
/// index after the first child — which reorders the network.
pub(super) fn power_endpoints(ctx: &StageCtx) -> Result<Vec<(usize, Vec3)>, String> {
    let landmarks = ctx.input_dir.join("landmarks.json");
    if !landmarks.is_file() {
        return Ok(crate::stagekit::monument::connects::read(ctx)?
            .iter()
            .enumerate()
            .flat_map(|(index, m)| {
                m.connects.iter().filter(|c| c.kind == "Power").map(move |c| (index, c.position))
            })
            .collect());
    }
    let table = connects(ctx.trace)?;
    let mut out = Vec::new();
    for (index, monument) in read_monuments(&landmarks)?.iter().enumerate() {
        // A monument the dump never saw would silently contribute no endpoints, which is a wrong
        // answer wearing the shape of a right one.
        let entries = table
            .get(&monument.name)
            .ok_or_else(|| format!("no pathConnects dump for {}", monument.name))?;
        out.extend(entries.iter().map(|local| (index, monument.world(*local))));
    }
    Ok(out)
}

fn read_monuments(path: &Path) -> Result<Vec<Monument>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let root = json::parse(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut out = Vec::new();
    for entry in root.get("monuments").map(Value::array).unwrap_or_default() {
        let name = entry.get("name").and_then(Value::string).unwrap_or_default().to_string();
        let position = entry.get("position").and_then(Value::vec3).unwrap_or([0.0; 3]);
        let rotation = entry.get("rotation").map(Value::array).unwrap_or_default();
        let component = |at: usize, fallback: f32| {
            rotation.get(at).and_then(Value::f32).unwrap_or(fallback)
        };
        let scale = entry.get("scale").and_then(Value::vec3).unwrap_or([1.0; 3]);
        out.push(Monument {
            name,
            position: v3(position[0], position[1], position[2]),
            rotation: quat(
                component(0, 0.0),
                component(1, 0.0),
                component(2, 0.0),
                component(3, 1.0),
            ),
            scale: v3(scale[0], scale[1], scale[2]),
        });
    }
    Ok(out)
}

/// A `monuments.json` that actually carries `pathConnects`, beside the trace or under the collection.
///
/// `pathConnects` is static prefab data, so any dump that has them answers for any trace (the same
/// argument `connects::prefab_connects` and `monument::rules` make). Existence is the wrong test:
/// world captures run with `MAPX_MONUMENT_RULES=0`, and borrowing one of those routes no powerline
/// while looking like it ran.
fn locate_connects(trace: &Path) -> Result<PathBuf, String> {
    let has_connects =
        |path: &Path| std::fs::read(path).map(|b| contains(&b, b"\"pathConnects\"")).unwrap_or(false);
    let own = trace.join("monuments.json");
    if has_connects(&own) {
        return Ok(own);
    }
    let mut siblings: Vec<PathBuf> = trace
        .parent()
        .map(|collection| {
            std::fs::read_dir(collection)
                .map(|entries| {
                    entries
                        .flatten()
                        .map(|e| e.path().join("monuments.json"))
                        .filter(|p| has_connects(p))
                        .collect()
                })
                .unwrap_or_default()
        })
        .unwrap_or_default();
    siblings.sort();
    crate::formats::runstate::same_build_first(trace, &mut siblings);
    siblings.into_iter().next().ok_or_else(|| {
        format!(
            "no monuments.json beside or under {} carries pathConnects — every world capture runs \
             with MAPX_MONUMENT_RULES=0, so a dedicated rules trace has to be present",
            trace.display()
        )
    })
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

/// Prefab name -> the root-relative position of each `TerrainPathConnect` whose `Type` is `Power`,
/// in `GetComponentsInChildren` order.
///
/// A dump that predates `MonumentDump` walking every autospawn folder silently omits the roadside
/// monuments: a monument with no `Power` connect and one whose connects were never captured are the
/// same shape with different answers.
fn connects(trace: &Path) -> Result<BTreeMap<String, Vec<Vec3>>, String> {
    let path = locate_connects(trace)?;
    let path = path.as_path();
    // Never parse this dump whole (it is ~1 GB); see [`json::DUMP_NOISE`] and
    // [`json::deflated_file`] — deflated once and shared with `monument::rules`.
    let text = json::deflated_file(path, json::DUMP_NOISE)?;
    let root =
        json::parse_skipping(&text, json::DUMP_NOISE).map_err(|e| format!("{}: {e}", path.display()))?;
    power_connects(&root).map_err(|why| format!("{}: {why}", path.display()))
}

/// `Err` distinguishes the two ways the dump can fail to answer: no `pathConnects` key anywhere,
/// and a `pathConnects` that predates `$rootPosition`. Reporting the second as the first sends the
/// reader after the wrong file.
pub(super) fn power_connects(root: &Value) -> Result<BTreeMap<String, Vec<Vec3>>, String> {
    let mut table: BTreeMap<String, Vec<Vec3>> = BTreeMap::new();
    let mut recorded = false;
    for entry in root.array() {
        let Some(name) = entry.get("name").and_then(Value::string) else { continue };
        let Some(connects) = entry.get("pathConnects") else { continue };
        recorded = true;
        let mut power = Vec::new();
        for connect in connects.array() {
            if connect.get("Type").and_then(Value::string) != Some("Power") {
                continue;
            }
            // `$rootPosition`, not `$localPosition`: fishing_village_b's Power connect is nested a
            // level down, so its local position is relative to a parent the dump does not carry.
            let Some(at) = connect.get("$rootPosition") else {
                return Err(format!(
                    "the Power connect on {name} carries no $rootPosition — this dump predates it, \
                     so use one from a capture whose MonumentDump wrote it"
                ));
            };
            let axis = |name: &str| at.get(name).and_then(Value::f32).unwrap_or(0.0);
            power.push(v3(axis("x"), axis("y"), axis("z")));
        }
        table.insert(name.to_string(), power);
    }
    if !recorded {
        return Err("carries no pathConnects — the stage cannot find its endpoints".to_string());
    }
    Ok(table)
}
