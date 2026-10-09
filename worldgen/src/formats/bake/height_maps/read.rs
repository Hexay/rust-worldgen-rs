//! [`Library::read`] — the `prefabbake --write-heights` JSON into a [`Library`].

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use super::{AlphaObject, Collider, Level, Library, Mesh, Object, WaterObject};
use crate::formats::bake::fields;
use crate::formats::json::{self, Value};
use crate::unity::matrix::Matrix4x4;
use crate::unity::{v3, Vec3};

/// The bake's 16 floats as a [`Matrix4x4`], transposed from Unity's column-major flat layout.
///
/// The same conversion `stagekit::dungeon::bake::matrix` and `envvolume::bake::template` do, and for the same
/// reason: read straight through, the translation lands in the last row and every composed position
/// is wrong by the rotation.
fn matrix(v: Option<&Value>) -> Result<Matrix4x4, String> {
    let a = v.map(Value::array).unwrap_or_default();
    if a.len() != 16 {
        return Err(format!("a local matrix has {} floats, not 16", a.len()));
    }
    let at = |i: usize| a[i].f32().unwrap_or(0.0);
    let mut m = [[0.0f32; 4]; 4];
    for c in 0..4 {
        for r in 0..4 {
            m[r][c] = at(c * 4 + r);
        }
    }
    Ok(Matrix4x4 { m })
}

/// The shared mesh table, and each entry's id → its index in it.
fn read_meshes(root: &Value, path: &Path) -> Result<(Vec<Mesh>, HashMap<String, usize>), String> {
    let mut meshes = Vec::new();
    let mut by_id: HashMap<String, usize> = HashMap::new();
    let Some(Value::Object(table)) = root.get("meshes") else {
        return Err(format!("{}: no mesh table — bake with --content", path.display()));
    };
    for (id, entry) in table {
        let aabb = entry.get("aabb");
        let vertices: Vec<Vec3> =
            entry.get("vertices").map(Value::array).unwrap_or_default().iter().map(|v| fields::vec3(Some(v))).collect();
        let indices: Vec<u32> = entry
            .get("indices")
            .map(Value::array)
            .unwrap_or_default()
            .iter()
            .filter_map(Value::f32)
            .map(|f| f as u32)
            .collect();
        if !indices.len().is_multiple_of(3) {
            return Err(format!("mesh {id} has {} indices, not whole triangles", indices.len()));
        }
        if let Some(bad) = indices.iter().find(|i| **i as usize >= vertices.len()) {
            return Err(format!("mesh {id} indexes vertex {bad} past {}", vertices.len()));
        }
        by_id.insert(id.to_string(), meshes.len());
        meshes.push(Mesh {
            center: fields::vec3(aabb.and_then(|a| a.get("center"))),
            extent: fields::vec3(aabb.and_then(|a| a.get("extent"))),
            vertices,
            indices,
            hull: None,
        });
    }
    Ok((meshes, by_id))
}

/// `convex_hulls.json` beside the bake, as `worldgen-lab cook-convex` writes it: mesh id →
/// `{"planes": [[nx, ny, nz, d], ...], "vertices": [[x, y, z], ...]}`. Absent is not an error here;
/// a convex collider whose mesh got no hull is, in [`Library::read`].
fn read_hulls(path: &Path, meshes: &mut [Mesh], by_id: &HashMap<String, usize>) -> Result<(), String> {
    let path = path.with_file_name("convex_hulls.json");
    let Ok(text) = std::fs::read_to_string(&path) else { return Ok(()) };
    let root = json::parse(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    let Value::Object(table) = root else { return Err(format!("{}: not an object", path.display())) };
    let floats = |v: &Value| v.array().iter().filter_map(Value::f32).collect::<Vec<f32>>();
    for (id, entry) in table {
        let Some(&at) = by_id.get(id.as_str()) else { continue };
        let planes = entry.get("planes").map(Value::array).unwrap_or_default().iter().map(floats);
        let planes: Vec<[f32; 4]> = planes
            .map(|p| <[f32; 4]>::try_from(p).map_err(|_| format!("{}: mesh {id} has a plane without 4 floats", path.display())))
            .collect::<Result<_, _>>()?;
        let vertices = entry.get("vertices").map(Value::array).unwrap_or_default().iter().map(|v| fields::vec3(Some(v))).collect();
        meshes[at].hull = Some(crate::unity::physx::convex::Hull { planes, vertices });
    }
    Ok(())
}

/// An entry's `chain` — prefabbake's top-down `[qx, qy, qz, qw, sx, sy, sz, px, py, pz]` levels
/// below the prefab root. Empty for a bake that predates it.
pub(crate) fn read_chain(entry: &Value) -> Vec<Level> {
    entry
        .get("chain")
        .map(Value::array)
        .unwrap_or_default()
        .iter()
        .map(|level| {
            let a = level.array();
            let at = |i: usize, fallback: f32| a.get(i).and_then(Value::f32).unwrap_or(fallback);
            Level {
                rotation: crate::unity::quat::quat(at(0, 0.0), at(1, 0.0), at(2, 0.0), at(3, 1.0)),
                scale: v3(at(4, 1.0), at(5, 1.0), at(6, 1.0)),
                position: v3(at(7, 0.0), at(8, 0.0), at(9, 0.0)),
            }
        })
        .collect()
}

/// One height or water object. `kind` names the component in errors.
fn read_object(entry: &Value, prefab: &str, kind: &str, by_id: &HashMap<String, usize>) -> Result<Object, String> {
    let go = entry.get("name").and_then(Value::string).unwrap_or_default().to_string();
    let local = matrix(entry.get("local"))?;
    let rotation = fields::rotation(entry.get("rotation"));
    let chain = read_chain(entry);
    let position = fields::vec3(entry.get("position"));
    // A bake predating the pose fields leaves the chain at identity, which is the right failure: the
    // object still places, and the raycast is then exactly as wrong as it was before they existed
    // rather than silently reading a zero quaternion.
    let scale = match entry.get("scale") {
        Some(v) => fields::vec3(Some(v)),
        None => v3(1.0, 1.0, 1.0),
    };
    let order = entry.get("order").and_then(Value::f32).map(|f| f as u32);
    // No collider means `GetComponent<Collider>()` returns null and `Process` throws. Refused loudly
    // rather than skipped: a silently dropped object is a residual with no name on it. Water's one
    // case is the modding prefab `water_toxic_cube`, which procgen never places — so it loads as
    // `Empty` rather than failing the whole library.
    let Some(collider) = entry.get("collider").filter(|v| !matches!(v, Value::Null)) else {
        if kind == "AddToWaterMap" {
            return Ok(Object { name: go, local, position, rotation, scale, chain, collider: Collider::Empty, order });
        }
        return Err(format!("{prefab}'s {go} carries an {kind} with no collider"));
    };
    let collider = match collider.get("kind").and_then(Value::string).unwrap_or_default() {
        "BoxCollider" => Collider::Box { center: fields::vec3(collider.get("center")), size: fields::vec3(collider.get("size")) },
        // A STRING, and it has to be. A path id is 64-bit and this parser holds every number as
        // `f64`: read as one, -8329494666756494802 comes back as ...336 and misses the table, which
        // the reader can only report as an absent mesh. `"mesh": null` is `Collider::Empty`.
        "MeshCollider" => match collider.get("mesh").and_then(Value::string) {
            None => Collider::Empty,
            Some(id) => {
                let at = by_id.get(id).copied().ok_or_else(|| {
                    format!("{prefab}'s {go} references mesh {id}, which the table does not carry — bake with --content")
                })?;
                if matches!(collider.get("convex"), Some(Value::Bool(true))) {
                    Collider::Convex(at)
                } else {
                    Collider::Mesh(at)
                }
            }
        },
        other => return Err(format!("{prefab}'s {go} has an unported collider kind {other:?}")),
    };
    Ok(Object { name: go, local, position, rotation, scale, chain, collider, order })
}

impl Library {
    /// [`Self::read`], memoised on the path: one `ProcessProceduralObjects` asks for the bake twice
    /// (height/water, then alpha) and it runs at two orders. A bake never changes under a run.
    /// Failures are not kept, so a missing file is re-reported by each caller.
    pub(crate) fn shared(path: &Path) -> Result<Arc<Library>, String> {
        static MEMO: OnceLock<Mutex<Vec<(PathBuf, Arc<Library>)>>> = OnceLock::new();
        let memo = MEMO.get_or_init(|| Mutex::new(Vec::new()));
        if let Some(hit) = memo
            .lock()
            .ok()
            .and_then(|memo| memo.iter().find(|(key, _)| key == path).map(|(_, library)| Arc::clone(library)))
        {
            return Ok(hit);
        }
        let library = Arc::new(Library::read(path)?);
        if let Ok(mut memo) = memo.lock() {
            memo.push((path.to_path_buf(), Arc::clone(&library)));
        }
        Ok(library)
    }

    pub(crate) fn read(path: &Path) -> Result<Library, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let root = json::parse(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        // The shared table first, so a collider can be resolved to an index as it is read.
        let (mut meshes, by_id) = read_meshes(&root, path)?;
        read_hulls(path, &mut meshes, &by_id)?;

        let mut objects: HashMap<String, Vec<Object>> = HashMap::new();
        let mut waters: HashMap<String, Vec<WaterObject>> = HashMap::new();
        let mut alphas: HashMap<String, Vec<AlphaObject>> = HashMap::new();
        for prefab in root.get("prefabs").map(Value::array).unwrap_or_default() {
            let name = prefab.get("name").and_then(Value::string).unwrap_or_default().to_string();
            let list = |key: &str| prefab.get(key).map(Value::array).unwrap_or_default();
            let here = list("objects")
                .iter()
                .map(|e| read_object(e, &name, "AddToHeightMap", &by_id))
                .collect::<Result<Vec<_>, _>>()?;
            // Absent from a bake that predates water objects, which then runs none.
            let water_here = list("waterObjects")
                .iter()
                .map(|e| {
                    Ok(WaterObject {
                        object: read_object(e, &name, "AddToWaterMap", &by_id)?,
                        auto_topology: matches!(e.get("autoTopology"), Some(Value::Bool(true))),
                        body: e.get("waterBody").and_then(Value::f32).map(|f| f as i32),
                    })
                })
                .collect::<Result<Vec<_>, String>>()?;
            let alpha_here = list("alphaObjects")
                .iter()
                .map(|e| {
                    Ok(AlphaObject {
                        name: e.get("name").and_then(Value::string).unwrap_or_default().to_string(),
                        local: matrix(e.get("local"))?,
                        center: fields::vec3(e.get("center")),
                        size: fields::vec3(e.get("size")),
                    })
                })
                .collect::<Result<Vec<_>, String>>()?;
            let key = name.to_ascii_lowercase();
            objects.insert(key.clone(), here);
            waters.insert(key.clone(), water_here);
            alphas.insert(key, alpha_here);
        }
        let library = Library { objects, waters, alphas, meshes };
        library.require_hulls(path)?;
        Ok(library)
    }
}
