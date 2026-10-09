//! `placement-matrices.json` — the transform `World.SpawnPrefab` actually handed
//! `ApplyTerrainPlacements`, as raw IEEE bits.
//!
//! # Why this exists rather than reading `landmarks.json`
//!
//! `landmarks.json` records the monument's `Transform` *after* it is spawned:
//!
//! ```csharp
//! { "rotation", ... transform.rotation ... },
//! { "scale",    Xyz(transform.lossyScale) },
//! ```
//!
//! `Transform.lossyScale` is a decomposition of the world matrix, not the argument anyone passed —
//! it can reconstruct an exact `1.0` as `1.00000024`, and `Transform.rotation` can be an ulp out
//! likewise; position is exact in both. The game never sees either: `World.AddPrefab` passes its
//! own `rotation` and `scale` down to `ApplyTerrainPlacements`, and those are what this file records.
//!
//! **Bits, not decimals.** Every float here is also written in decimal by the probe; those are a
//! comment. Newtonsoft's float formatting is not something to stake a ulp on, and this module never
//! reads it.
//!
//! # Two kinds of record
//!
//! The probe hooks `ApplyTerrainPlacements`, whose postfix returns early on `placements.Length ==
//! 0`, so a monument whose prefab carries only `TerrainModifier`s never reached it and had no
//! record at all — leaving it on the `landmarks.json` transform with the same one-to-two-ulp error,
//! now applied to its modifiers. It also hooks `ApplyTerrainModifiers`, and each record says which
//! it came from in `source`.
//!
//! **A monument carrying both emits both**, with byte-identical `pos`/`rot`/`scale` — the two
//! postfixes see the same three arguments from the same `World.SpawnPrefab` frame. So the thing
//! that matters is not choosing between them but *not counting them twice*: a duplicate entry in
//! the per-prefab queue hands the second monument of that prefab the first one's position, which is
//! the same fault the `index != 0` filter below exists to prevent. [`by_prefab`] collapses them.
//!
//! [`Source::Placement`] wins the collapse because only that record carries `localToWorld` and its
//! inverse; for the transform itself the choice is immaterial, and asserting that is what
//! `tests::a_monument_with_both_kinds_yields_one_spawn` does.
//!
//! **A record with no `source` at all is a placement.** Captures predating the modifier hook are
//! untagged and consist only of placement records. An *unrecognised* tag is an error rather than a default,
//! because a silently misfiled record is precisely the failure this module exists to remove.

use std::collections::HashMap;

use crate::formats::json::{self, raw_bits, Value};
use crate::unity::quat::Quat;
use crate::unity::Vec3;

/// Which postfix produced a record. See the module comment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Source {
    /// `ApplyTerrainPlacements` — the only kind that carries the matrices.
    Placement,
    /// `ApplyTerrainModifiers`, for a prefab with no `TerrainPlacement` at all.
    Modifier,
}

/// One `ApplyTerrainPlacements` or `ApplyTerrainModifiers` call's monument transform.
#[derive(Debug)]
pub(crate) struct Spawn {
    pub(crate) full_name: String,
    pub(crate) source: Source,
    pub(crate) position: Vec3,
    pub(crate) rotation: Quat,
    pub(crate) scale: Vec3,
}

pub(crate) const FILE: &str = "placement-matrices.json";

/// The trace's own dump unless it is capped, else an uncapped one from a capture of the same world
/// ([`crate::formats::runstate::same_world_where`]) — a whole-run `*` capture overflows the probe's record cap
/// at 4500, so the matrices come from a scoped sibling. Falls back to the local path, so a capped
/// dump with no sibling still errors in [`read`] and an absent one still reads as `None`.
pub(crate) fn locate(trace: &std::path::Path) -> std::path::PathBuf {
    crate::formats::runstate::same_world_where(trace, FILE, |path| !is_capped(path))
        .unwrap_or_else(|_| trace.to_path_buf())
        .join(FILE)
}

/// `capped` is the second key the probe writes, so the head answers without parsing ~20 MB.
fn is_capped(path: &std::path::Path) -> bool {
    use std::io::Read;
    let mut head = [0u8; 512];
    let Ok(n) = std::fs::File::open(path).and_then(|mut f| f.read(&mut head)) else { return true };
    let head = String::from_utf8_lossy(&head[..n]).replace([' ', '\n', '\r'], "");
    !head.contains("\"capped\":false")
}

/// Every record this file holds for `order`, in capture order.
///
/// `Ok(None)` means the trace predates the probe change — the caller falls back to `landmarks.json`
/// and must say so, because that fallback is worth about a ulp of uv.
pub(crate) fn read(path: &std::path::Path, order: i64) -> Result<Option<Vec<Spawn>>, String> {
    if !path.exists() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let root = json::parse(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    // A capped dump is a partial answer that would silently leave some monuments on the imprecise
    // transform, which is exactly the failure this module exists to remove.
    if root.get("capped") == Some(&Value::Bool(true)) {
        return Err(format!("{} is capped — re-capture, the tail is missing", path.display()));
    }
    let mut spawns = Vec::new();
    for record in root.get("records").map(Value::array).unwrap_or_default() {
        if record.get("order").and_then(Value::i64) != Some(order) {
            continue;
        }
        // One record per `TerrainPlacement`, not per monument — the probe's postfix loops
        // `for (i = 0; i < placements.Length; i++)` and all of them carry the same monument
        // transform. Keeping every one would hand the second copy to the *next* monument of the
        // same prefab and silently give it the first monument's position.
        if record.get("index").and_then(Value::i64) != Some(0) {
            continue;
        }
        let name = record
            .get("fullName")
            .and_then(Value::string)
            .ok_or("placement-matrices record has no fullName")?;
        spawns.push(Spawn {
            full_name: name.to_string(),
            source: source(record)?,
            position: raw_bits::vec3(record, "pos")?,
            rotation: raw_bits::quaternion(record, "rot")?,
            scale: raw_bits::vec3(record, "scale")?,
        });
    }
    Ok(Some(spawns))
}

/// The records keyed by prefab, one per *monument*, each list still in capture order so repeated
/// prefabs pair up with the monuments in the order the stage placed them.
///
/// A monument that carries both placements and modifiers produced a record from each postfix, and
/// the two are byte-identical in the only fields anyone reads here. They are collapsed on the
/// transform bits rather than on adjacency: nothing guarantees the two postfixes are recorded next
/// to each other, and two monuments of one prefab cannot share a position, so the transform is the
/// monument's identity. See the module comment for why leaving both in is a correctness bug and not
/// merely redundant.
pub(crate) fn by_prefab(spawns: Vec<Spawn>) -> HashMap<String, Vec<Spawn>> {
    let mut map: HashMap<String, Vec<Spawn>> = HashMap::new();
    for spawn in spawns {
        let queue: &mut Vec<Spawn> = map.entry(spawn.full_name.clone()).or_default();
        match queue.iter().position(|seen| transform_bits(seen) == transform_bits(&spawn)) {
            // Placement wins, for the matrices it alone carries — see the module comment.
            Some(at) if spawn.source == Source::Placement && queue[at].source == Source::Modifier => {
                queue[at] = spawn;
            }
            Some(_) => {}
            None => queue.push(spawn),
        }
    }
    map
}

/// The monument's identity: every float of its transform, as raw bits.
fn transform_bits(spawn: &Spawn) -> [u32; 10] {
    let p = spawn.position;
    let r = spawn.rotation;
    let s = spawn.scale;
    [
        p.x.to_bits(), p.y.to_bits(), p.z.to_bits(),
        r.x.to_bits(), r.y.to_bits(), r.z.to_bits(), r.w.to_bits(),
        s.x.to_bits(), s.y.to_bits(), s.z.to_bits(),
    ]
}

fn source(record: &Value) -> Result<Source, String> {
    match record.get("source").and_then(Value::string) {
        // Untagged captures predate the modifier hook and hold placements only.
        None | Some("placement") => Ok(Source::Placement),
        Some("modifier") => Ok(Source::Modifier),
        Some(other) => Err(format!("placement-matrices record has unknown source {other:?}")),
    }
}

#[cfg(test)]
mod tests;
