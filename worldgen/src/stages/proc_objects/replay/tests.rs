//! Offline replays of the height half at 4500/1337, from `MAPX_PROCOBJ_REPLAY=<dir holding
//! procobj-objects.bin>` and `MAPX_TRACES`. Each prints as it finishes, so a long run reports early.

mod cells;
mod variants;

use std::path::Path;
use std::time::Instant;

use super::*;
use crate::unity::physx::raycast::Mode;
use crate::formats::bake::height_maps;
use crate::unity::physx::actor_bounds;
use crate::stages::proc_objects::height::{cast_over, Report, Search};
use crate::terrain::{Terrain, POSITION_Y};

#[derive(Clone, Copy, Debug)]
enum Bounds {
    /// `actor_bounds` over the recorded `m_LocalAABB` — the stage's rule before `collider_bounds`.
    Corner,
    /// `collider_bounds`, the stage's rule.
    Physx,
}

#[derive(Clone, Copy, Debug)]
enum Pose {
    /// As the run that wrote the dump composed it.
    Dumped,
    /// Recomputed from the placement and chain: level-by-level rotation, the engine's `lossyScale`.
    Unity,
    /// [`Pose::Unity`] plus `Transform.position` walked up the hierarchy instead of the matrix's
    /// translation column.
    UnityPosition,
    /// [`Pose::UnityPosition`] with the root rotation normalised as a `Transform.rotation` setter
    /// would — four divides by the magnitude.
    RootNormDiv,
    /// The same with one reciprocal and four multiplies.
    RootNormRecip,
    /// Managed `Quaternion.Normalize` under Mono: the dot evaluated in double and narrowed once.
    RootNormWideDot,
    /// SIMD `rsqrtss` estimate refined by one Newton step, then four multiplies.
    RootNormRsqrt,
    /// Divide, the dot summed `((w²+z²)+y²)+x²`.
    RootNormDivRev,
    /// Divide, the dot summed pairwise `(x²+y²)+(z²+w²)`.
    RootNormDivPairs,
    /// Divide, the dot summed pairwise `(w²+z²)+(y²+x²)`.
    RootNormDivPairsRev,
}

/// The root rotation as the engine would store it under `pose`'s normalisation.
fn normalised_root(q: crate::unity::quat::Quat, pose: Pose) -> crate::unity::quat::Quat {
    use crate::unity::quat::quat;
    let dot32 = q.x * q.x + q.y * q.y + q.z * q.z + q.w * q.w;
    match pose {
        Pose::RootNormDiv => {
            let m = dot32.sqrt();
            quat(q.x / m, q.y / m, q.z / m, q.w / m)
        }
        Pose::RootNormDivRev | Pose::RootNormDivPairs | Pose::RootNormDivPairsRev => {
            let (xx, yy, zz, ww) = (q.x * q.x, q.y * q.y, q.z * q.z, q.w * q.w);
            let d = match pose {
                Pose::RootNormDivRev => ((ww + zz) + yy) + xx,
                Pose::RootNormDivPairs => (xx + yy) + (zz + ww),
                _ => (ww + zz) + (yy + xx),
            };
            let m = d.sqrt();
            quat(q.x / m, q.y / m, q.z / m, q.w / m)
        }
        Pose::RootNormRecip => {
            let k = 1.0 / dot32.sqrt();
            quat(q.x * k, q.y * k, q.z * k, q.w * k)
        }
        Pose::RootNormWideDot => {
            let (x, y, z, w) = (q.x as f64, q.y as f64, q.z as f64, q.w as f64);
            let m = ((x * x + y * y + z * z + w * w) as f32).sqrt();
            quat(q.x / m, q.y / m, q.z / m, q.w / m)
        }
        Pose::RootNormRsqrt => {
            #[cfg(target_arch = "x86_64")]
            // SAFETY: SSE is baseline on x86_64 (the `cfg` above); these intrinsics take and return values only.
            let r = unsafe {
                use std::arch::x86_64::*;
                _mm_cvtss_f32(_mm_rsqrt_ss(_mm_set_ss(dot32)))
            };
            #[cfg(not(target_arch = "x86_64"))]
            let r = 1.0 / dot32.sqrt();
            let k = r * (1.5 - 0.5 * dot32 * r * r);
            quat(q.x * k, q.y * k, q.z * k, q.w * k)
        }
        _ => q,
    }
}

struct Fixture {
    recorded: Vec<Recorded>,
    input: Vec<i16>,
    truth: Vec<i16>,
    terrain: Terrain,
}

fn shorts(path: &Path) -> Vec<i16> {
    let bytes = std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    le::values(&bytes, i16::from_le_bytes).collect()
}

fn fixture() -> Fixture {
    let dir = crate::testkit::input("MAPX_PROCOBJ_REPLAY");
    // The boundary must be the same world and build as the MAPX_PROCOBJ_REPLAY dump.
    let snapshots = crate::testkit::trace("25675327-4500-1337/snapshots");
    Fixture {
        recorded: read(&std::fs::read(dir.join("procobj-objects.bin")).unwrap()).unwrap(),
        input: shorts(&snapshots.join("170-GenerateWireMeshes/height.bin")),
        truth: shorts(&snapshots.join("172-ProcessProceduralObjects/height.bin")),
        terrain: Terrain::new(4500, POSITION_Y),
    }
}

/// The object with `pose` applied — a copy only when the pose actually changes.
fn posed(r: &Recorded, pose: Pose) -> std::borrow::Cow<'_, Object> {
    match (pose, r.placement) {
        (Pose::Dumped, _) | (_, None) => std::borrow::Cow::Borrowed(&r.object),
        (_, Some(mut root)) => {
            root.rotation = normalised_root(root.rotation, pose);
            posed_from(r, pose, root)
        }
    }
}

fn posed_from(r: &Recorded, pose: Pose, root: height_maps::Level) -> std::borrow::Cow<'_, Object> {
    let o = &r.object;
    let rotation = height_maps::world_rotation(root, &r.chain);
    let scale = height_maps::lossy_scale(root, &r.chain);
    let position =
        if matches!(pose, Pose::Unity) { o.position } else { height_maps::world_position(root, &r.chain) };
    std::borrow::Cow::Owned(Object {
        index: o.index,
        name: o.name.clone(),
        collider: o.collider,
        position,
        rotation,
        scale,
        exact_scale: None,
        local_to_world: o.local_to_world,
        world_to_local: o.world_to_local,
        bounds: o.bounds,
        bounds_size: o.bounds_size,
        vertices: o.vertices.clone(),
        indices: o.indices.clone(),
    })
}

/// `o` with `bounds` and `bounds_size` taken under `rule`.
fn bounded<'a>(r: &Recorded, mut o: std::borrow::Cow<'a, Object>, rule: Bounds) -> std::borrow::Cow<'a, Object> {
    let (bounds, size) = match rule {
        Bounds::Corner => {
            let (min, max) = actor_bounds(&o.local_to_world, r.lo, r.hi);
            ((min, max), crate::unity::v3(max.x - min.x, max.y - min.y, max.z - min.z))
        }
        Bounds::Physx => match crate::stages::proc_objects::spawned::collider_bounds(&o) {
            Some(b) => ((b.min(), b.max()), b.size()),
            None => return o,
        },
    };
    let object = o.to_mut();
    object.bounds = bounds;
    object.bounds_size = size;
    o
}

fn run(f: &Fixture, mode: Mode, rule: Bounds, pose: Pose, search: Search) -> Vec<i16> {
    let mut height = f.input.clone();
    let mut report = Report::default();
    for r in &f.recorded {
        let o = bounded(r, posed(r, pose), rule);
        let (min, max) = o.bounds;
        cast_over(&f.terrain, mode, search, &o, f.terrain.height_res, min, max, &mut height, &mut report);
    }
    height
}

fn score(height: &[i16], truth: &[i16]) -> (usize, usize) {
    height.iter().zip(truth).fold((0, 0), |(differ, big), (a, b)| {
        let d = (*a as i32 - *b as i32).abs();
        (differ + (d > 0) as usize, big + (d >= 3) as usize)
    })
}
