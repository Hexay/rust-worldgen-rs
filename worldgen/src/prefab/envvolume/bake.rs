//! The per-prefab `EnvironmentVolume` library, and the scene set built from it.
//!
//! [`crate::prefab::envvolume::Scene`] normally comes from `env_volumes.json` — the volumes the game
//! accumulated as it placed prefabs. A worker generating an uncaptured seed has no such file, but
//! the set is derived state: `World.AddPrefab` does `if (!Cached) SpawnPrefab(...)`, so every prefab
//! placed at an earlier order really is instantiated with its colliders. The missing input is
//! therefore a per-prefab library, produced by `tools/prefabbake` from the shipped bundles, and
//! this is the reader and the composer.
//!
//! # Volumes no authored hierarchy holds
//!
//! `EnvironmentVolumeTrigger.Awake` adds an `EnvironmentVolume` to a GameObject that has none, so the
//! scene holds volumes the asset scenes do not (`powerplant_1`, `military_tunnel_1`, three caves;
//! 18 at 4500/1337). The bake synthesises them — `tools/prefabbake` `VOLUME_TRIGGERS` — and marks the
//! artefact `awakeVolumes`; [`Library::read`] refuses one without it, since a short set turns a
//! rejection into an acceptance.
//!
//! # Why the composition is trustworthy
//!
//! Composing each baked local with a captured placement reproduces the volumes the game
//! instantiated to f32 rounding. The readback imprecision the game records — `lossyScale
//! (1.00000012, 1.0, 1.0)` where the authored value is exactly 1 — falls straight out of
//! column-magnitude decomposition, so no Unity-private algorithm is involved. See WORKER-PLAN §3a.

use std::collections::HashMap;
use std::path::Path;

mod scene;
pub(crate) use scene::scene_from_placements;
#[cfg(test)]
mod tests;

use crate::prefab::envvolume::Collider;
use crate::formats::json::{self, Value};
use crate::unity::matrix::Matrix4x4;
use crate::formats::bake::fields;
use crate::unity::{v3, Vec3};

/// One volume as the prefab authors it: a transform relative to the prefab root, plus the shape the
/// overlap query will see.
pub(crate) struct Template {
    pub(crate) name: String,
    /// Row-major, composed from the prefab root down. The root's own Transform is excluded — these
    /// come from asset *scenes*, where a root sits at its scene layout position.
    pub(crate) local: Matrix4x4,
    pub(crate) type_flags: i32,
    pub(crate) layer: i32,
    pub(crate) active: bool,
    pub(crate) collider: Collider,
    /// A `MeshCollider`'s local AABB — `m_LocalAABB` on the Mesh, as `(center, extent)`.
    ///
    /// `Some` is the shape's *broad phase* only: the volume still has no exact overlap test, so it
    /// stays [`Collider::Unsupported`] and a query it survives is `Undecided` rather than a hit.
    /// `None` means the bake could not resolve the mesh, and that is refused rather than dropped —
    /// a volume with no bounds is skipped by every query, which is a false ACCEPT.
    pub(crate) mesh_aabb: Option<(Vec3, Vec3)>,
    pub(crate) mesh: bool,
}

pub(crate) struct Library {
    by_prefab: HashMap<String, Vec<Template>>,
}

impl Library {
    pub(crate) fn read(path: &Path) -> Result<Library, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let root = json::parse(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        if root.get("awakeVolumes").and_then(Value::bool) != Some(true) {
            return Err(format!(
                "{} predates awakeVolumes: it lacks the volumes EnvironmentVolumeTrigger.Awake adds, \
                 so a gate could miss a rejection — re-run scripts/bake/bake.sh",
                path.display()
            ));
        }
        let mut by_prefab = HashMap::new();
        for prefab in root.get("prefabs").map(Value::array).unwrap_or_default() {
            let name = prefab.get("name").and_then(Value::string).unwrap_or_default().to_string();
            let mut templates = Vec::new();
            for entry in prefab.get("volumes").map(Value::array).unwrap_or_default() {
                templates.push(template(entry)?);
            }
            by_prefab.insert(name, templates);
        }
        if by_prefab.is_empty() {
            return Err(format!("{} lists no prefabs", path.display()));
        }
        Ok(Library { by_prefab })
    }

    pub(crate) fn get(&self, prefab: &str) -> Option<&[Template]> {
        self.by_prefab.get(prefab).map(Vec::as_slice)
    }
}

fn template(entry: &Value) -> Result<Template, String> {
    let flat = entry.get("local").map(Value::array).unwrap_or_default();
    if flat.len() != 16 {
        return Err(format!("a volume's local matrix has {} elements, expected 16", flat.len()));
    }
    let at = |i: usize| flat[i].f32().unwrap_or(0.0);
    // The artefact is column-major (Unity's own flat layout); `Matrix4x4` here is row-major.
    let mut m = [[0.0f32; 4]; 4];
    for c in 0..4 {
        for r in 0..4 {
            m[r][c] = at(c * 4 + r);
        }
    }

    let kind = entry.get("collider");
    let (collider, mesh) = match kind.and_then(|k| k.get("kind")).and_then(Value::string) {
        // No collider on the GameObject: `UpdateTrigger` builds the box from the component's own
        // Center/Size, so those fields ARE the shape.
        None => (
            Collider::Box { center: fields::vec3(entry.get("center")), size: fields::vec3(entry.get("size")) },
            false,
        ),
        Some("BoxCollider") => {
            let c = kind.unwrap();
            (
                Collider::Box { center: fields::vec3(c.get("center")), size: fields::vec3(c.get("size")) },
                false,
            )
        }
        Some("MeshCollider") => (Collider::Unsupported, true),
        Some("component") => (
            Collider::Box { center: fields::vec3(entry.get("center")), size: fields::vec3(entry.get("size")) },
            false,
        ),
        Some(other) => {
            return Err(format!(
                "a volume carries a {other}, which has no exact overlap test and is not a shape the \
                 corpus has ever shown — refusing rather than approximating it"
            ))
        }
    };

    Ok(Template {
        name: entry.get("name").and_then(Value::string).unwrap_or_default().to_string(),
        local: Matrix4x4 { m },
        type_flags: entry.get("typeValue").and_then(Value::i64).unwrap_or(0) as i32,
        layer: entry.get("layer").and_then(Value::i64).unwrap_or(0) as i32,
        // The bake writes these as JSON bools. Read with `i64` they come back `None`, and a
        // `unwrap_or(true)` then hides it completely — every volume would claim to be active
        // whatever the artefact said, which is a false ACCEPT in the gate downstream.
        active: entry.get("active").and_then(Value::bool).unwrap_or(true),
        collider,
        mesh,
        mesh_aabb: kind.and_then(|k| k.get("aabb")).and_then(|a| {
            Some((
                vec3_obj(a.get("center")?)?,
                vec3_obj(a.get("extent")?)?,
            ))
        }),
    })
}

/// An `{x,y,z}` object, as the bake writes a mesh AABB — distinct from [`vec3`], which reads the
/// three-element arrays the rest of the artefact uses.
fn vec3_obj(value: &Value) -> Option<Vec3> {
    let a = value.array();
    let at = |i: usize| a.get(i).and_then(Value::f32);
    Some(v3(at(0)?, at(1)?, at(2)?))
}
