use super::Ctx;
use crate::prefab::terrain_checks;
use crate::stagekit::placer::{self, Prefab};
use crate::unity::quat::{self, Quat};
use crate::prefab::terrainanchor;
use crate::unity::{self, Vec3};

/// `min_rotation`, `max_rotation`, `rotation_delta` — all three static.
///
/// **`min_rotation` is 0, not 10**, and the `.cctor` IL is the proof rather than the field order
/// ILSpy renders:
///
/// ```text
/// IL_0011: ldsfld  int32 PlaceCliffs::rotation_delta   // still 0
/// IL_0016: stsfld  int32 PlaceCliffs::min_rotation     // min_rotation = 0
/// IL_0022: ldc.i4.s 10
/// IL_0024: stsfld  int32 PlaceCliffs::rotation_delta   // = 10, only now
/// ```
///
/// `min_rotation = rotation_delta` is declared above `rotation_delta = 10`, so the static
/// initialiser reads it while it is still zero. The sweep therefore opens at `j = 0`, whose
/// `k = -1` and `k = +1` rungs are the same five poses evaluated twice and which contributes 0 to
/// `parentAngle`.
const MIN_ROTATION: i32 = 0;
const MAX_ROTATION: i32 = 60;
const ROTATION_DELTA: i32 = 10;

/// `offsets`, built from `offset_c` / `offset_l` / `offset_r`. Order matters: it is the search
/// order, and the first offset that yields a placement wins.
const OFFSETS: [Vec3; 5] = [
    Vec3 { x: 0.0, y: 0.0, z: 0.0 },
    Vec3 { x: -0.75, y: 0.0, z: 0.0 },
    Vec3 { x: 0.75, y: 0.0, z: 0.0 },
    Vec3 { x: 0.0, y: 0.0, z: -0.75 },
    Vec3 { x: 0.0, y: 0.0, z: 0.75 },
];

/// The rotation × mirror × offset search at one scale. Returns the accepted candidate's `j` (the
/// unmirrored angle, which is what accumulates) and its pose.
pub(super) fn search(
    ctx: &Ctx,
    prefab: &Prefab,
    child: Vec3,
    anchor: Vec3,
    parent_rot: Quat,
    ladder: f32,
) -> Option<(i32, Vec3, Quat, Vec3)> {
    let r = ctx.repeat;
    // Spelled as the C# nests it; hand-hoisting the loop invariants gains nothing (LLVM licm's
    // them). See PERF-PLACERS.
    let mut j = MIN_ROTATION;
    while j <= MAX_ROTATION {
        for k in [-1i32, 1] {
            // At `j == 0` both `k` build the same rotation, so `k = +1` retries the five poses
            // `k = -1` just rejected — only reached when all of them failed, and it counts nothing.
            if j == 0 && k == 1 {
                continue;
            }
            for offset in OFFSETS {
                let mut scale = prefab.local_scale * ladder;
                let mut rot = quat::Quat::euler(0.0, (k * j) as f32, 0.0).mul(parent_rot);
                let mut pos = anchor - rot.rotate(quat::scale(child, scale) + offset);

                let norm_x = ctx.sampler.normalize_x(pos.x);
                let norm_z = ctx.sampler.normalize_z(pos.z);
                if r.filter_mode & placer::PIVOT_POINT != 0 {
                    // Against the constant 0.5, not against a roll — the chain draws nothing here.
                    let factor = ctx.filter.factor(ctx.sampler, norm_x, norm_z, true, 0.0);
                    if placer::pivot_rejects(factor, 0.5) {
                        continue;
                    }
                }
                let height = ctx.sampler.get_height_norm(norm_x, norm_z);
                if height < r.min_terrain_height as f32 || height > r.max_terrain_height as f32 {
                    continue;
                }
                let normal = ctx.sampler.get_normal_norm(norm_x, norm_z);
                if unity::UP.angle(normal) < r.cutoff_slope as f32 {
                    continue;
                }

                let mut trace = crate::prefab::decor_component::no_trace();
                crate::prefab::decor_component::apply(
                    &prefab.decor,
                    ctx.sampler,
                    ctx.world_seed,
                    &mut pos,
                    &mut rot,
                    &mut scale,
                    &mut trace,
                );

                // The repeat order: anchors, height band, checks, filters, water, volumes. NOT the
                // dart's order — see the module header.
                let anchor_filter =
                    (r.filter_mode & placer::TERRAIN_ANCHOR_POINTS != 0).then_some(ctx.filter);
                if !terrainanchor::apply_mode(
                    &prefab.terrain_anchors,
                    ctx.sampler,
                    anchor_filter,
                    r.anchor_mode,
                    &mut pos,
                    rot,
                    scale,
                ) {
                    continue;
                }
                if pos.y < r.min_cliff_height as f32 || pos.y > r.max_cliff_height as f32 {
                    continue;
                }
                let check_filter =
                    (r.filter_mode & placer::TERRAIN_CHECK_POINTS != 0).then_some(ctx.filter);
                if !terrain_checks::apply_terrain_checks(
                    &prefab.terrain_checks,
                    ctx.sampler,
                    pos,
                    rot,
                    scale,
                    check_filter,
                ) {
                    continue;
                }
                if !terrain_checks::apply_terrain_filters(
                    &prefab.terrain_filters,
                    ctx.sampler,
                    pos,
                    rot,
                    scale,
                    None,
                ) {
                    continue;
                }
                // ApplyWaterChecks is a constant pass — no decor prefab carries one, which
                // `load_prefabs` pins through `has_unported_rules`.
                let passed = match ctx.scene {
                    Some(scene) => {
                        crate::prefab::envvolume::apply(&prefab.env_checks, scene, pos, rot, scale)
                            .unwrap_or_else(|m| panic!("{}: {m}", prefab.name))
                    }
                    None if prefab.env_checks.is_empty() => true,
                    None => panic!(
                        "{}: carries an EnvironmentVolumeCheck and no env_volumes.json was loaded",
                        prefab.name
                    ),
                };
                if !passed {
                    continue;
                }
                return Some((j, pos, rot, scale));
            }
        }
        j += ROTATION_DELTA;
    }
    None
}
