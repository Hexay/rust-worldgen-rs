//! `DecorAlign`'s slope branch. The three defaults-are-unchanged tests are the regression bar for
//! the 68 `DecorAlign`s in the corpus that never enter it.

use super::*;
use crate::oracle::bits::Same;
use crate::unity::quat::quat;
use crate::terrain::sample::Sampler;
use crate::unity::slerp;
use crate::terrain::Terrain;

/// A world small enough to hand-build: `height_res` 9, `splat_res` 4.
const SIZE: u32 = 8;

/// A height map that rises linearly in x, so `GetNormal` is a genuine slope rather than `up`.
fn ramp() -> Vec<i16> {
    let res = 9;
    (0..res * res).map(|i| ((i % res) as i16) * 512).collect()
}

fn with_sampler<R>(height: &[i16], body: impl FnOnce(&Sampler) -> R) -> R {
    let terrain = Terrain::new(SIZE, crate::terrain::POSITION_Y);
    let topology = vec![0i32; 16];
    let biome = vec![0u8; 16 * crate::terrain::BIOME_CHANNELS];
    let splat = vec![0u8; 16 * crate::terrain::SPLAT_CHANNELS];
    let sampler = Sampler {
        terrain: &terrain,
        height,
        topology: &topology,
        biome: &biome,
        splat: &splat,
        placement: None,
        slerp: slerp::Model::default(),
        wide_normals: true,
        disc: Default::default(),
    };
    body(&sampler)
}

fn apply(kind: Decor, sampler: &Sampler, pos: Vec3, rot: Quat, scale: Vec3) -> (Vec3, Quat, Vec3) {
    let (mut pos, mut rot, mut scale) = (pos, rot, scale);
    let mut sink = no_trace();
    kind.apply(sampler, 0, &mut pos, &mut rot, &mut scale, &mut sink);
    (pos, rot, scale)
}

fn align(slope_offset: Vec3, slope_scale: Vec3) -> Decor {
    Decor::Align { normal: 0.2, gradient: 0.2, slope_offset, slope_scale }
}

/// `GetSlope01` — spelled once here so a test can name the value the arm computes.
fn slope01(sampler: &Sampler, pos: Vec3) -> f32 {
    v3(0.0, 1.0, 0.0).angle(sampler.get_normal(pos)) * (1.0 / 90.0)
}

#[test]
fn defaults_leave_position_and_scale_untouched() {
    let height = ramp();
    with_sampler(&height, |sampler| {
        let pos = v3(1.5, 0.0, -2.25);
        let scale = v3(1.25, 0.75, 3.0);
        let rot = quat(0.0, 0.382_683_43, 0.0, 0.923_879_5);
        let kind = align(Vec3::default(), v3(1.0, 1.0, 1.0));
        let (out_pos, _, out_scale) = apply(kind, sampler, pos, rot, scale);
        assert!(out_pos.x.same(pos.x) && out_pos.y.same(pos.y) && out_pos.z.same(pos.z));
        assert!(out_scale.x.same(scale.x) && out_scale.y.same(scale.y) && out_scale.z.same(scale.z));
    });
}

/// The gate is `Vector3.operator!=`, which is approximate: a `SlopeScale` within Unity's ~1e-5 of
/// one must still take the untouched path, or 68 prefabs change behaviour on a float wobble.
#[test]
fn a_near_default_slope_scale_still_takes_the_untouched_path() {
    let height = ramp();
    with_sampler(&height, |sampler| {
        let scale = v3(1.25, 0.75, 3.0);
        let kind = align(v3(0.0, 0.0, 1e-7), v3(1.0, 1.000_000_1, 1.0));
        let pos = v3(1.5, 0.0, -2.25);
        let (out_pos, _, out_scale) = apply(kind, sampler, pos, crate::unity::quat::IDENTITY, scale);
        assert!(out_pos.x.same(pos.x) && out_pos.z.same(pos.z));
        assert!(out_scale.x.same(scale.x) && out_scale.y.same(scale.y) && out_scale.z.same(scale.z));
    });
}

/// A flat map still enters the branch — the gate is on the component's fields, not on the terrain —
/// but `slope` is 0 there, so `Lerp` returns `Vector3.one` and the scale survives bit-for-bit.
#[test]
fn a_flat_map_enters_the_branch_and_changes_nothing() {
    let height = vec![0i16; 81];
    with_sampler(&height, |sampler| {
        let scale = v3(1.25, 0.75, 3.0);
        let kind = align(Vec3::default(), v3(0.2, 1.0, 0.2));
        let (_, _, out_scale) = apply(kind, sampler, v3(1.5, 0.0, -2.25), crate::unity::quat::IDENTITY, scale);
        assert!(out_scale.x.same(scale.x) && out_scale.y.same(scale.y) && out_scale.z.same(scale.z));
    });
}

/// `watertreatment_pipe_access_point`'s configuration, at identity rotation — where
/// `Quaternion.Inverse(rot) * v` returns `v` bit-for-bit but `one + (SlopeScale - one)` still does
/// **not**: `0.2f - 1f` rounds to exactly `-0.8f`, and `1f + -0.8f` is `0.19999999`, one ulp below
/// `SlopeScale.x`. So the lerp target is not `SlopeScale`, and this pins that.
#[test]
fn slope_scale_at_identity_round_trips_through_one_and_loses_an_ulp() {
    let height = ramp();
    with_sampler(&height, |sampler| {
        let pos = v3(1.5, 0.0, -2.25);
        let scale = v3(1.25, 0.75, 3.0);
        let one = v3(1.0, 1.0, 1.0);
        let slope_scale = v3(0.2, 1.0, 0.2);
        let kind = align(Vec3::default(), slope_scale);
        let (_, _, out) = apply(kind, sampler, pos, crate::unity::quat::IDENTITY, scale);

        let slope = slope01(sampler, pos);
        assert!(slope > 0.0 && slope < 1.0, "the ramp must produce a real slope, got {slope}");
        let target = one + (slope_scale - one);
        assert_eq!(target.x.to_bits(), 0.199_999_988_f32.to_bits());
        assert!(!target.x.same(slope_scale.x), "the round trip through one is not the identity");

        let factor = one.lerp(target, slope);
        assert!(out.x.same((scale.x as f64 * factor.x as f64) as f32));
        assert!(out.y.same(scale.y), "SlopeScale.y is 1, so y is untouched");
        assert!(out.z.same((scale.z as f64 * factor.z as f64) as f32));
    });
}

/// The rotated case: `Quaternion.Inverse(rot)` turns `SlopeScale - one` into the prefab's own
/// frame, so a 90 degree yaw swaps which world axis each component shrinks.
#[test]
fn slope_scale_is_taken_through_the_inverse_rotation() {
    let height = ramp();
    with_sampler(&height, |sampler| {
        let pos = v3(1.5, 0.0, -2.25);
        let scale = v3(1.0, 1.0, 1.0);
        let slope_scale = v3(0.2, 1.0, 0.5);
        let rot = quat(0.0, 0.707_106_77, 0.0, 0.707_106_77);
        let (_, _, out) = apply(align(Vec3::default(), slope_scale), sampler, pos, rot, scale);

        let one = v3(1.0, 1.0, 1.0);
        let target = one + rot.inverse().rotate(slope_scale - one);
        let factor = one.lerp(target, slope01(sampler, pos));
        assert!(out.x.same(factor.x) && out.y.same(factor.y) && out.z.same(factor.z));
        // A yaw of 90 degrees maps the local x shrink onto world z and vice versa.
        assert!(factor.x > factor.z, "expected the x/z shrink to have swapped, got {factor:?}");
    });
}

/// The `SlopeOffset` half. No prefab in the corpus uses it, so this is the only thing pinning it:
/// three accumulating statements, `+x` along the gradient reference, `+y` along the normal,
/// **minus** `z` along the down-slope.
#[test]
fn slope_offset_accumulates_along_the_three_axes_with_z_subtracted() {
    let height = ramp();
    with_sampler(&height, |sampler| {
        let pos = v3(1.5, 0.0, -2.25);
        let slope_offset = v3(3.0, 5.0, 7.0);
        let (out, ..) =
            apply(align(slope_offset, v3(1.0, 1.0, 1.0)), sampler, pos, crate::unity::quat::IDENTITY, v3(1.0, 1.0, 1.0));

        let normal = sampler.get_normal(pos);
        let up = v3(0.0, 1.0, 0.0);
        let gradient_ref = if crate::unity::lookrotation::approx_eq(normal, up) {
            v3(0.0, 0.0, 1.0)
        } else {
            normal.cross(up)
        };
        let down_slope = normal.cross(gradient_ref);
        let step = slope_offset * slope01(sampler, pos);
        let expected = pos + gradient_ref * step.x + normal * step.y - down_slope * step.z;
        assert!(out.x.same(expected.x) && out.y.same(expected.y) && out.z.same(expected.z));
        assert!(!out.x.same(pos.x) || !out.z.same(pos.z), "the offset must actually move the site");
    });
}
