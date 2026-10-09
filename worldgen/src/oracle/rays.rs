//! Designed meshes and casts for the `MAPX_RAYCAST_TRACE` oracle (`probe/RaycastTrace.cs`), and the
//! scoring of the game's answers against `unity::physx::raycast`.
//!
//! Groups, by mesh and pose:
//! - `end` — one large front-facing triangle, cast at `maxDistance` swept across the hit distance,
//!   so the accept rule at the ray's end is read off the answers instead of fitted to a world.
//! - `rocks` — the 20 captured `1000-12345-procobj` meshes at their captured poses and cells: the
//!   scaled midphase path on real geometry.
//! - `rocks-unit` / `rocks-flat` — the same casts at unit scale (the identity-scale path, see
//!   [`physx_scales`]), with the captured rotation and with none (a road mesh's pose).

use std::fs;
use std::path::Path;

use crate::math::ulp;
use crate::oracle::procobj_reader::{pair, read_hits, read_objects, read_origins};
use crate::unity::physx::raycast::{self, Hit, Mode};
use crate::unity::physx::{Collider, Object};
use crate::unity::quat::{quat, Quat};
use crate::unity::{v3, Vec3};

mod score;
pub use score::score;

const CAST: usize = 72;
const ANSWER: usize = 73;
const FAR: f32 = 1.0e4;

pub(crate) struct Mesh {
    pub(crate) vertices: Vec<Vec3>,
    pub(crate) indices: Vec<u32>,
}

#[derive(Clone, Copy)]
pub(crate) struct Cast {
    pub(crate) mesh: u32,
    pub(crate) position: Vec3,
    pub(crate) rotation: Quat,
    pub(crate) scale: Vec3,
    pub(crate) origin: Vec3,
    pub(crate) direction: Vec3,
    pub(crate) max: f32,
}

pub(crate) struct Answer {
    pub(crate) hit: Option<(f32, Vec3, i32)>,
    pub(crate) position: Vec3,
    pub(crate) rotation: Quat,
    pub(crate) scale: Vec3,
}

pub(crate) const GROUPS: [&str; 4] = ["end", "rocks", "rocks-unit", "rocks-flat"];

pub(crate) fn group(cast: &Cast) -> usize {
    match cast.mesh {
        0 => 0,
        _ if cast.scale != v3(1.0, 1.0, 1.0) => 1,
        _ if cast.rotation == quat(0.0, 0.0, 0.0, 1.0) => 3,
        _ => 2,
    }
}

pub(crate) fn object(mesh: &Mesh, position: Vec3, rotation: Quat, scale: Vec3) -> Object {
    let identity = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];
    Object {
        index: 0,
        name: String::new(),
        collider: Collider::Mesh,
        position,
        rotation,
        scale,
        exact_scale: None,
        local_to_world: identity,
        world_to_local: identity,
        bounds: (Vec3::default(), Vec3::default()),
        bounds_size: Vec3::default(),
        vertices: mesh.vertices.clone(),
        indices: mesh.indices.clone(),
    }
}

/// The port's answer, posed as the game's readback says, at the mesh scale PhysX holds.
pub(crate) fn ours(mesh: &Mesh, cast: &Cast, answer: &Answer, scale: Vec3, max: f32) -> Option<Hit> {
    let o = object(mesh, answer.position, answer.rotation, scale);
    raycast::cast_hit(&o, cast.origin, cast.direction, max, scale, Mode::DEFAULT, None)
}

/// The `PxMeshScale` each cast ran against. Unity re-reads it from `lossyScale` only when
/// `localScale` changes — a rotation alone keeps the old one — and a fresh GameObject (identity
/// pose, unit scale) starts at exactly one. So a rotated unit-scale object never touched by a scale
/// stays on the identity path although its `lossyScale` reads an ulp off one.
pub(crate) fn physx_scales(meshes: usize, casts: &[Cast], answers: &[Answer]) -> Vec<Vec3> {
    let one = v3(1.0, 1.0, 1.0);
    let mut held = vec![(one, one); meshes];
    casts
        .iter()
        .zip(answers)
        .map(|(cast, answer)| {
            let (local, physx) = &mut held[cast.mesh as usize];
            if cast.scale != *local {
                (*local, *physx) = (cast.scale, answer.scale);
            }
            *physx
        })
        .collect()
}

fn designed(procobj: &Path) -> Result<(Vec<Mesh>, Vec<Cast>), String> {
    let floor = Mesh {
        vertices: vec![v3(-50.0, 0.0, -50.0), v3(-50.0, 0.0, 150.0), v3(150.0, 0.0, -50.0)],
        indices: vec![0, 1, 2],
    };
    let mut meshes = vec![floor];
    let mut casts = Vec::new();
    let down = v3(0.0, -1.0, 0.0);

    let positions = [v3(0.0, 0.0, 0.0), v3(12.5, -5.0005, 7.25), v3(731.3, 23.71, -1210.9), v3(-2210.4, 141.06, 1843.2)];
    let rotations = [quat(0.0, 0.0, 0.0, 1.0), Quat::euler(0.0, 37.0, 0.0), Quat::euler(2.5, 113.0, -1.75)];
    let scales = [v3(1.0, 1.0, 1.0), v3(0.9, 0.9, 0.9), v3(1.3, 0.8, 1.1)];
    let offsets = [(1.3, 2.7, 0.75), (-20.1, 33.3, 3.3), (40.7, -11.9, 17.9), (10.25, 10.5, 41.06), (-3.3, -44.1, 7.0), (6.2, 20.1, 0.1)];
    for &position in &positions {
        for &rotation in &rotations {
            for &scale in &scales {
                for &(a, b, h) in &offsets {
                    let origin = v3(position.x + a, position.y + h, position.z + b);
                    let probe = Cast { mesh: 0, position, rotation, scale, origin, direction: down, max: FAR };
                    let answer = Answer { hit: None, position, rotation, scale };
                    let Some(hit) = ours(&meshes[0], &probe, &answer, scale, FAR) else { continue };
                    for max in sweep(hit.distance) {
                        casts.push(Cast { max, ..probe });
                    }
                }
            }
        }
    }

    let read = |name: &str| fs::read(procobj.join(name)).map_err(|e| format!("{name}: {e}"));
    let objects = pair(read_objects(&read("procobj-meshes.bin")?)?, read_hits(&read("procobj-hits.bin")?)?)?;
    let origins = read_origins(&read("procobj-origins.bin")?)?;
    for (scaled, flat) in [(true, false), (false, false), (false, true)] {
        for ((object, hits), origin) in objects.iter().zip(&origins) {
            meshes.push(Mesh { vertices: object.vertices.clone(), indices: object.indices.clone() });
            let mesh = (meshes.len() - 1) as u32;
            let rotation = if flat { quat(0.0, 0.0, 0.0, 1.0) } else { object.rotation };
            let scale = if scaled { object.scale } else { v3(1.0, 1.0, 1.0) };
            for z in hits.z.0..=hits.z.1 {
                for x in hits.x.0..=hits.x.1 {
                    let at = origin.at(x, z);
                    casts.push(Cast { mesh, position: object.position, rotation, scale, origin: at, direction: down, max: origin.height });
                }
            }
        }
    }
    Ok((meshes, casts))
}

/// `maxDistance` around a hit at `d`: every ulp near `d` and near `d - 1e-3`, and a coarse ramp
/// below `d` wide enough to cross a scaled tolerance.
fn sweep(d: f32) -> Vec<f32> {
    let mut out = Vec::new();
    for centre in [d, d - 1.0e-3] {
        for k in -3i32..=3 {
            out.push(ulp::nudge(centre, k));
        }
    }
    for j in -4..=50 {
        out.push(d - j as f32 * 5.0e-5);
    }
    out
}

pub fn write_inputs(path: &Path, procobj: &Path) -> Result<(usize, usize), String> {
    let (meshes, casts) = designed(procobj)?;
    let mut bytes = Vec::new();
    let put = |v: f32, b: &mut Vec<u8>| b.extend_from_slice(&v.to_le_bytes());
    bytes.extend_from_slice(&(meshes.len() as i32).to_le_bytes());
    for mesh in &meshes {
        bytes.extend_from_slice(&(mesh.vertices.len() as i32).to_le_bytes());
        for v in &mesh.vertices {
            for c in [v.x, v.y, v.z] {
                put(c, &mut bytes);
            }
        }
        bytes.extend_from_slice(&(mesh.indices.len() as i32).to_le_bytes());
        for i in &mesh.indices {
            bytes.extend_from_slice(&(*i as i32).to_le_bytes());
        }
    }
    for c in &casts {
        bytes.extend_from_slice(&(c.mesh as i32).to_le_bytes());
        let r = c.rotation;
        for f in [c.position.x, c.position.y, c.position.z, r.x, r.y, r.z, r.w, c.scale.x, c.scale.y, c.scale.z] {
            put(f, &mut bytes);
        }
        for f in [c.origin.x, c.origin.y, c.origin.z, c.direction.x, c.direction.y, c.direction.z, c.max] {
            put(f, &mut bytes);
        }
    }
    fs::write(path, &bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok((meshes.len(), casts.len()))
}

struct Reader<'a>(&'a [u8], usize);

impl Reader<'_> {
    fn i32(&mut self) -> i32 {
        let v = i32::from_le_bytes(self.0[self.1..self.1 + 4].try_into().unwrap());
        self.1 += 4;
        v
    }
    fn f32(&mut self) -> f32 {
        f32::from_bits(self.i32() as u32)
    }
    fn v3(&mut self) -> Vec3 {
        v3(self.f32(), self.f32(), self.f32())
    }
    fn quat(&mut self) -> Quat {
        quat(self.f32(), self.f32(), self.f32(), self.f32())
    }
}

pub(crate) fn read(input: &Path, answers: &Path) -> Result<(Vec<Mesh>, Vec<Cast>, Vec<Answer>), String> {
    let raw = fs::read(input).map_err(|e| format!("{}: {e}", input.display()))?;
    let mut r = Reader(&raw, 0);
    let mut meshes = Vec::new();
    for _ in 0..r.i32() {
        let vertices = (0..r.i32()).map(|_| r.v3()).collect();
        let indices = (0..r.i32()).map(|_| r.i32() as u32).collect();
        meshes.push(Mesh { vertices, indices });
    }
    let mut casts = Vec::new();
    while r.1 + CAST <= raw.len() {
        let mesh = r.i32() as u32;
        let (position, rotation, scale) = (r.v3(), r.quat(), r.v3());
        let (origin, direction, max) = (r.v3(), r.v3(), r.f32());
        casts.push(Cast { mesh, position, rotation, scale, origin, direction, max });
    }
    let raw = fs::read(answers).map_err(|e| format!("{}: {e}", answers.display()))?;
    if raw.len() != casts.len() * ANSWER {
        return Err(format!("{} casts but {} answer bytes", casts.len(), raw.len()));
    }
    let answers = raw
        .as_chunks::<ANSWER>()
        .0
        .iter()
        .map(|c| {
            let mut r = Reader(&c[1..], 0);
            let (distance, point, triangle) = (r.f32(), r.v3(), r.i32());
            let _bary = r.v3();
            let hit = (c[0] == 1).then_some((distance, point, triangle));
            Answer { hit, position: r.v3(), rotation: r.quat(), scale: r.v3() }
        })
        .collect();
    Ok((meshes, casts, answers))
}
