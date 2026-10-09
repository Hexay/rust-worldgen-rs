//! `PreventBuildingMonumentTag.All` and the one gate that reads it,
//! `PlaceWaterTreatmentPipes.IsValidLocation`.
//!
//! A tag registers in `Awake`, so the set is every active tag inside every prefab spawned so far —
//! monuments, and anything else `World.AddPrefab` instantiated. Each is its GameObject's first
//! collider turned into an [`Obb`] by `TryGetVolume`; `tools/prefabbake` records the collider and
//! the prefab-local matrix under `"prevent"` in `MAPX_PATH_CONNECTS`.

use std::collections::HashMap;

use crate::formats::json::{self, Value};
use crate::unity::matrix::Matrix4x4;
use crate::unity::quat::Quat;
use crate::unity::{v3, Vec3};

enum Collider {
    Box { center: Vec3, size: Vec3 },
    Sphere { center: Vec3, radius: f32 },
    Capsule { center: Vec3, radius: f32, height: f32, direction: i64 },
    /// `Collider.bounds`: the mesh's `m_LocalAABB` corners through `localToWorld`, axis-aligned.
    Mesh { center: Vec3, extent: Vec3 },
}

struct Tag {
    /// An error is kept, not raised: it only matters if a placed prefab carries the tag.
    collider: Result<Collider, String>,
    local: Matrix4x4,
}

pub(crate) struct Library {
    tags: HashMap<String, Vec<Tag>>,
}

impl Library {
    pub(crate) fn open(bakes: &crate::runtime::inputs::Bakes) -> Result<Library, String> {
        let path = bakes
            .path_connects
            .as_deref()
            .ok_or_else(|| "MAPX_PATH_CONNECTS is unset — build it with tools/prefabbake --write-connects".to_string())?;
        let shown = path.display();
        let text = std::fs::read_to_string(path).map_err(|e| format!("{shown}: {e}"))?;
        let root = json::parse(&text).map_err(|e| format!("{shown}: {e}"))?;
        let mut tags: HashMap<String, Vec<Tag>> = HashMap::new();
        let mut any_field = false;
        for prefab in root.get("prefabs").map(Value::array).unwrap_or_default() {
            let Some(entries) = prefab.get("prevent") else { continue };
            any_field = true;
            let name = prefab.get("name").and_then(Value::string).unwrap_or_default().to_lowercase();
            for entry in entries.array() {
                let tag_name = entry.get("name").and_then(Value::string).unwrap_or_default().to_string();
                let collider = collider(entry.get("collider")).map_err(|e| format!("{name} {tag_name}: {e}"));
                let local = crate::stagekit::dungeon::bake::matrix(entry.get("local"))?;
                tags.entry(name.clone()).or_default().push(Tag { collider, local });
            }
        }
        if !any_field {
            return Err(format!(
                "{shown} predates the PreventBuildingMonumentTag bake — re-run scripts/bake/bake.sh"
            ));
        }
        Ok(Library { tags })
    }

    /// Every volume inside the listed placements, in spawn order. `rotation` is the one the
    /// placed `Transform` holds; see `stagekit::monument::connects::stored_rotation`.
    pub(crate) fn volumes<'a>(
        &self,
        placed: impl Iterator<Item = (&'a str, Vec3, Quat, Vec3)>,
    ) -> Result<Vec<Volume>, String> {
        let mut out = Vec::new();
        for (name, position, rotation, scale) in placed {
            let Some(tags) = self.tags.get(name) else { continue };
            let root = Matrix4x4::trs(position, rotation, scale);
            for tag in tags {
                let world = crate::unity::matrix::multiply(&root, &tag.local);
                let (at, rot, lossy) = crate::unity::matrix::decompose(&world);
                let obb = match *tag.collider.as_ref().map_err(Clone::clone)? {
                    Collider::Box { center, size } => Obb::new(at, lossy, rot, center, size),
                    Collider::Capsule { center, radius, height, direction } => {
                        let d = radius * 2.0;
                        let mut size = v3(d, d, d);
                        match direction {
                            0 => size.x = height.max(d),
                            1 => size.y = height.max(d),
                            _ => size.z = height.max(d),
                        }
                        Obb::new(at, lossy, rot, center, size)
                    }
                    Collider::Mesh { center, extent } => {
                        let (mut lo, mut hi) = (v3(f32::MAX, f32::MAX, f32::MAX), v3(f32::MIN, f32::MIN, f32::MIN));
                        for corner in 0..8 {
                            let pick = |bit: i32, c: f32, e: f32| if corner & bit != 0 { c + e } else { c - e };
                            let p = world.multiply_point_3x4(v3(
                                pick(1, center.x, extent.x),
                                pick(2, center.y, extent.y),
                                pick(4, center.z, extent.z),
                            ));
                            lo = v3(lo.x.min(p.x), lo.y.min(p.y), lo.z.min(p.z));
                            hi = v3(hi.x.max(p.x), hi.y.max(p.y), hi.z.max(p.z));
                        }
                        let half = (hi - lo) * 0.5;
                        Obb::new(lo + half, v3(1.0, 1.0, 1.0), crate::unity::quat::IDENTITY, v3(0.0, 0.0, 0.0), half * 2.0)
                    }
                    Collider::Sphere { center, radius } => {
                        let d = radius * 2.0 * lossy.x.abs().max(lossy.y.abs()).max(lossy.z.abs());
                        let centre = world.multiply_point_3x4(center);
                        Obb::new(centre, v3(1.0, 1.0, 1.0), crate::unity::quat::IDENTITY, v3(0.0, 0.0, 0.0), v3(d, d, d))
                    }
                };
                let radius = obb.extents.magnitude();
                out.push(Volume { obb, radius });
            }
        }
        Ok(out)
    }
}

fn collider(v: Option<&Value>) -> Result<Collider, String> {
    let v = v.ok_or("no collider on the tagged GameObject — TryGetVolume returns false")?;
    let number = |k: &str| v.get(k).and_then(Value::f32).unwrap_or(0.0);
    let center = crate::formats::bake::fields::vec3(v.get("center"));
    match v.get("kind").and_then(Value::string) {
        Some("box") => Ok(Collider::Box { center, size: crate::formats::bake::fields::vec3(v.get("size")) }),
        Some("sphere") => Ok(Collider::Sphere { center, radius: number("radius") }),
        Some("mesh") if v.get("extent").is_some() => {
            Ok(Collider::Mesh { center, extent: crate::formats::bake::fields::vec3(v.get("extent")) })
        }
        Some("capsule") => Ok(Collider::Capsule {
            center,
            radius: number("radius"),
            height: number("height"),
            direction: v.get("direction").and_then(Value::i64).unwrap_or(1),
        }),
        other => Err(format!("collider {other:?} is not ported — TryGetVolume would use its world bounds")),
    }
}

/// `OBB(position, scale, rotation, bounds)` — what `new OBB(transform, bounds)` forwards to.
pub(crate) struct Obb {
    position: Vec3,
    extents: Vec3,
    right: Vec3,
    up: Vec3,
    forward: Vec3,
}

impl Obb {
    fn new(position: Vec3, scale: Vec3, rotation: Quat, center: Vec3, size: Vec3) -> Obb {
        let scaled = v3(scale.x * center.x, scale.y * center.y, scale.z * center.z);
        Obb {
            position: position + rotation.rotate(scaled),
            extents: v3(scale.x * size.x * 0.5, scale.y * size.y * 0.5, scale.z * size.z * 0.5),
            right: rotation.rotate(v3(1.0, 0.0, 0.0)),
            up: rotation.rotate(v3(0.0, 1.0, 0.0)),
            forward: rotation.rotate(v3(0.0, 0.0, 1.0)),
        }
    }

    /// `OBB.ClosestPoint`: clamp along each axis, and the target itself when it is inside.
    fn closest_point(&self, target: Vec3) -> Vec3 {
        let lhs = target - self.position;
        let mut result = self.position;
        let mut inside = 0;
        for (axis, extent) in [(self.right, self.extents.x), (self.up, self.extents.y), (self.forward, self.extents.z)] {
            let along = lhs.dot(axis);
            if along > extent {
                result = result + axis * extent;
            } else if along < -extent {
                result = result - axis * extent;
            } else {
                inside += 1;
                result = result + axis * along;
            }
        }
        if inside == 3 { target } else { result }
    }
}

pub(crate) struct Volume {
    obb: Obb,
    radius: f32,
}

/// `IsValidLocation`: rejected within `padding` of any volume. The sphere pre-test compares against
/// `num * num` unstored, so it is evaluated wide.
pub(crate) fn is_valid(volumes: &[Volume], padding: f32, pos: Vec3) -> bool {
    volumes.iter().all(|volume| {
        let reach = padding + volume.radius;
        let d = pos - volume.obb.position;
        let square = (f64::from(d.x) * f64::from(d.x) + f64::from(d.y) * f64::from(d.y) + f64::from(d.z) * f64::from(d.z)) as f32;
        if f64::from(square) > f64::from(reach) * f64::from(reach) {
            return true;
        }
        let e = pos - volume.obb.closest_point(pos);
        let distance =
            ((f64::from(e.x) * f64::from(e.x) + f64::from(e.y) * f64::from(e.y) + f64::from(e.z) * f64::from(e.z)) as f32).sqrt();
        distance >= padding
    })
}

#[cfg(test)]
mod tests;
