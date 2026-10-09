//! Composing the library into a [`Scene`] from what the run has placed.

use super::{Library, Template};
use crate::prefab::envvolume::{Collider, Scene, Volume};
use crate::unity::matrix::{decompose, multiply, Matrix4x4};
use crate::unity::quat::Quat;
use crate::unity::{v3, Vec3};

impl Library {
    /// The library at `path`, parsed once per process.
    ///
    /// Every monument gate, the cliff and decor placers and the dungeon each ask for a scene, and a
    /// full `generate` asks a hundred-odd times — each one re-reading and re-parsing the same 1.7 MB
    /// artefact that cannot change mid-run. The composition still runs per call, because the
    /// placement list it walks grows as the run places prefabs; only the parse is shared.
    ///
    /// Keyed on nothing because a process is configured with exactly one `Bakes::env_volumes`. The
    /// error is cloned rather than cached-and-returned-by-reference so a failure reports identically
    /// on every call instead of only the first.
    pub(crate) fn shared(path: &std::path::Path) -> Result<&'static Library, String> {
        static LIBRARY: std::sync::OnceLock<Result<Library, String>> = std::sync::OnceLock::new();
        LIBRARY
            .get_or_init(|| Library::read(path))
            .as_ref()
            .map_err(String::clone)
    }
}

/// The scene's volume set, built from what the port has placed so far.
///
/// One entry per placed prefab per template. `bounds` is composed rather than left `None`: a volume
/// without it is skipped by `Volume::aabb_overlaps` and therefore matches nothing, which is a false
/// ACCEPT — the exact failure `envvolume` exists to prevent.
pub(crate) fn scene_from_placements(placements: &[(String, Vec3, Quat, Vec3)], library: &Library) -> Result<Scene, String> {
    let mut volumes = Vec::new();
    for (prefab, position, rotation, scale) in placements {
        let Some(templates) = library.get(prefab) else { continue };
        let placement = Matrix4x4::trs(*position, *rotation, *scale);
        for t in templates {
            let world = multiply(&placement, &t.local);
            let (pos, rot, lossy) = decompose(&world);
            let mut volume = Volume {
                name: t.name.clone(),
                type_flags: t.type_flags,
                position: pos,
                rotation: rot,
                lossy_scale: lossy,
                layer: t.layer,
                active: t.active,
                collider: t.collider,
                collider_kind: if t.mesh { "MeshCollider".into() } else { "BoxCollider".into() },
                bounds: None,
            };
            volume.bounds = derive_bounds(&volume, t)?;
            volumes.push(volume);
        }
    }
    Ok(Scene { volumes, ..Scene::default() })
}

/// `Collider.bounds` — the world AABB the broad phase indexes.
///
/// Both shapes reduce to the same job: put a local box through the volume's world transform and take
/// the axis-aligned extent of the result. For a `BoxCollider` that box is the collider's own
/// centre and size; for a `MeshCollider` it is the mesh's `m_LocalAABB`, which is why no vertices
/// are needed. A mesh the bake could not resolve has neither, and is refused rather than left
/// unbounded — `Volume::aabb_overlaps` skips a volume with no bounds, so it would match nothing and
/// turn a rejection into an acceptance.
///
/// A mesh volume's *narrow* phase is still absent: the collider stays `Unsupported`, so surviving
/// this AABB makes the query `Undecided`, never a hit.
fn derive_bounds(volume: &Volume, template: &Template) -> Result<Option<(Vec3, Vec3)>, String> {
    let local = if template.mesh {
        let Some((center, extent)) = template.mesh_aabb else {
            return Err(format!(
                "{} is a MeshCollider volume whose mesh the bake could not resolve, so its \
                 broad-phase AABB is unknown — re-run tools/prefabbake with --content \
                 content.bundle, which is where the collider meshes live",
                volume.name
            ));
        };
        crate::unity::gjk::Bounds { center, extents: extent }
    } else {
        match volume.collider {
            Collider::Box { center, size } => crate::unity::gjk::Bounds::from_size(center, size),
            Collider::Unsupported => return Ok(None),
        }
    };

    // The same construction `Obb::new` uses, so a mesh volume's AABB is posed exactly as a box
    // volume's would be.
    let obb = crate::unity::gjk::Obb::new(volume.position, volume.lossy_scale, volume.rotation, local);
    let e = obb.extents;
    let axis = |v: Vec3, s: f32| v3(v.x * s, v.y * s, v.z * s);
    let (r, u, f) = (axis(obb.right, e.x), axis(obb.up, e.y), axis(obb.forward, e.z));
    let half = v3(
        r.x.abs() + u.x.abs() + f.x.abs(),
        r.y.abs() + u.y.abs() + f.y.abs(),
        r.z.abs() + u.z.abs() + f.z.abs(),
    );
    Ok(Some((obb.position, half)))
}
