//! Scoring the spawn list against `prefabs.json`.
//!
//! The oracle is every record with `category == "Dungeon"`, in file order — `World.AddPrefab`'s
//! insertion order, which `WorldSerialization` preserves. It carries the prefab id, the position,
//! the **euler** rotation and the scale, which between them pin everything the stage decides.
//!
//! ## What size 1000 does and does not prove
//!
//! A single entrance. That exercises phases 2, 3, 4, 5, 6 and 8 end to end — the station choice,
//! the pathfinder with `diagonals: false`, the cell fill, the whole descent, and both halves of the
//! link search. It does **not** exercise phase 7 at all (no rails at this size, so the stage never
//! enters it), and it exercises the multi-entrance branches of phase 3 — the
//! `secondary`/`unconnected` promotion, the `FindClosest` monument grouping, the failed-search
//! retirement — only as far as one entrance's four stubs reach. **The 4500 leg is unmeasured.**
//!
//! ## Rotation
//!
//! `prefabs.json` stores the rotation as euler degrees, because that is what `PrefabData` holds. The
//! port therefore compares `quat::euler_angles(rotation)` against it rather than the quaternion —
//! the same decomposition `World.AddPrefab` runs, so this is a comparison of like with like and not
//! a relaxation.
//!
//! The oracle records the sign of a negative zero, so a `-0` against `0` here is a **real
//! disagreement** and is scored as a miss.

use std::path::Path;

use crate::formats::json::{self, Value};
use crate::unity::{v3, Vec3};

use crate::stagekit::dungeon::grid_dump::Prefab;
use super::spawn::{self, Spawn};

pub(crate) struct Actual {
    pub(crate) id: u32,
    pub(crate) position: Vec3,
    pub(crate) euler: Vec3,
    pub(crate) scale: Vec3,
}

#[derive(Default)]
pub(crate) struct Summary {
    pub(crate) matched: usize,
    pub(crate) total: usize,
    pub(crate) spawned: usize,
    pub(crate) failures: Vec<String>,
}

impl Summary {
    pub(crate) fn is_exact(&self) -> bool {
        self.matched == self.total && self.spawned == self.total && self.failures.is_empty()
    }

    pub(crate) fn headline(&self) -> String {
        format!(
            "Dungeon prefabs {}/{} exact ({} spawned by the port)",
            self.matched, self.total, self.spawned
        )
    }
}

pub(crate) fn report(trace: &Path, prefabs: &[Prefab], spawns: &[Spawn]) -> Result<Summary, String> {
    let expected = read(&trace.join("prefabs.json"))?;
    let mut summary =
        Summary { matched: 0, total: expected.len(), spawned: spawns.len(), failures: Vec::new() };
    if expected.is_empty() {
        return Err(format!(
            "{} holds no records with category \"Dungeon\" — nothing to score against",
            trace.join("prefabs.json").display()
        ));
    }
    if spawns.len() != expected.len() {
        summary
            .failures
            .push(format!("count: game {} spawns, port {}", expected.len(), spawns.len()));
    }

    for (index, want) in expected.iter().enumerate() {
        let Some(got) = spawns.get(index) else { break };
        let prefab = &prefabs[got.prefab];
        let euler = got.rotation.euler_angles();
        let mut wrong = Vec::new();
        if prefab.id != want.id {
            wrong.push(format!("id {} != {}", prefab.id, want.id));
        }
        if !same(got.position, want.position) {
            wrong.push(format!("position {:?} != {:?}", got.position, want.position));
        }
        if !same(euler, want.euler) {
            wrong.push(format!("rotation {euler:?} != {:?}", want.euler));
        }
        if !same(got.scale, want.scale) {
            wrong.push(format!("scale {:?} != {:?}", got.scale, want.scale));
        }
        if wrong.is_empty() {
            summary.matched += 1;
        } else {
            summary
                .failures
                .push(format!("[{index}] {}: {}", spawn::name(prefabs, got), wrong.join(", ")));
        }
    }
    Ok(summary)
}

/// Bit-for-bit, including the sign of a zero — which the oracle records and the port must therefore
/// reproduce. `to_bits` rather than `==` for exactly that reason.
fn same(a: Vec3, b: Vec3) -> bool {
    a.x.to_bits() == b.x.to_bits()
        && a.y.to_bits() == b.y.to_bits()
        && a.z.to_bits() == b.z.to_bits()
}

fn read(path: &Path) -> Result<Vec<Actual>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let parsed = json::parse(&text)?;
    let mut out = Vec::new();
    for entry in parsed.array() {
        if entry.get("category").and_then(Value::string) != Some("Dungeon") {
            continue;
        }
        let axis = |key: &str| -> Result<Vec3, String> {
            let v = entry.get(key).ok_or_else(|| format!("Dungeon record has no {key}"))?;
            let f = |name: &str| {
                v.get(name).and_then(Value::f32).ok_or_else(|| format!("{key}.{name} is not a float"))
            };
            Ok(v3(f("x")?, f("y")?, f("z")?))
        };
        out.push(Actual {
            id: entry.get("id").and_then(Value::i64).ok_or("Dungeon record has no id")? as u32,
            position: axis("position")?,
            euler: axis("rotation")?,
            scale: axis("scale")?,
        });
    }
    Ok(out)
}
