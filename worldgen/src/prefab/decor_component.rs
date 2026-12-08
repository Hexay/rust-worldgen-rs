//! `DecorComponent` — the per-candidate jitter `PlaceMonuments` applies before it scores a position.
//!
//! These do draw randomness, but **not from the stage's seed**: each one derives its own seed from
//! the candidate position, `pos.Seed(World.Seed) + n`. That is why the monument draw trace contains
//! runs of `SeedRandom` calls whose state does not chain from the stage stream — they are these.
//! It also means they are individually predictable without replaying the stage.
//!
//! `DecorComponentEx.ApplyDecorComponents` iterates the array and stops at the first component that
//! is not on the prefab root, so a non-root component ends the walk rather than being skipped.

use crate::formats::json::Value;
use crate::unity::lookrotation;
use crate::unity::quat::Quat;
use crate::terrain::sample::Sampler;
use crate::math::seed;
use crate::unity::{v3, Vec3};

#[derive(Clone, Copy, Debug)]
pub(crate) enum Decor {
    Offset { min: Vec3, max: Vec3 },
    Rotate { min: Vec3, max: Vec3 },
    Scale { min: Vec3, max: Vec3 },
    Align { normal: f32, gradient: f32, slope_offset: Vec3, slope_scale: Vec3 },
    /// `DecorSwim`. Rewrites `pos.y` to the water surface; see the TODO on its arm.
    Swim,
    /// `DecorFlip`. One `Value` draw; on `<= 0.5` it spins the prefab a half turn about one of its
    /// own axes. `flip_forward` is `FlipAxis.Y`, which turns about `rot * Vector3.forward`; `X` and
    /// `Z` share the other branch and turn about `rot * Vector3.up`.
    Flip { flip_forward: bool },
    Transform { position: Vec3, rotation: Vec3, scale: Vec3 },
}

#[derive(Clone, Copy, Debug)]
pub struct DecorComponent {
    pub(crate) kind: Decor,
    pub(crate) is_root: bool,
}

/// `SeedEx.Seed(this Vector3, uint)` since 27148878: each product and partial sum is stored to a
/// float local, so it rounds to f32 at every step; `WholePart` then truncates through `long` and
/// wraps to `uint`, or yields 0 outside `long`'s range (and for NaN).
pub(crate) fn seed_vec3(v: Vec3, base_seed: u32) -> u32 {
    let x = (v.x as f64 * 10.0) as f32;
    let y = (v.y as f64 * 100.0) as f32;
    let z = (v.z as f64 * 1000.0) as f32;
    let sum = ((x as f64 + y as f64) as f32 as f64 + z as f64) as f32;
    base_seed.wrapping_add(whole_part(sum as f64))
}

fn whole_part(sum: f64) -> u32 {
    if sum > -9.223372036854776e18 && sum < 9.223372036854776e18 {
        sum as i64 as u32
    } else {
        0
    }
}

/// Called with `(seed before, seed after, result)` for every draw, in order — the shape the
/// probe records, so a replay can be diffed against `monument-draws.bin` draw for draw.
pub(crate) type Trace<'a> = &'a mut dyn FnMut(u32, u32, f32);

pub(crate) fn no_trace() -> impl FnMut(u32, u32, f32) {
    |_, _, _| {}
}

/// `Transform.ApplyDecorComponents`. Every component kind has a body; `DecorAlign` and `DecorSwim`
/// draw no RNG.
pub(crate) fn apply(
    components: &[DecorComponent],
    sampler: &Sampler,
    world_seed: u32,
    pos: &mut Vec3,
    rot: &mut Quat,
    scale: &mut Vec3,
    trace: Trace,
) {
    for component in components {
        if !component.is_root {
            break;
        }
        component.kind.apply(sampler, world_seed, pos, rot, scale, trace);
    }
}

fn range(seed: &mut u32, min: f32, max: f32, trace: &mut Trace) -> f32 {
    let before = *seed;
    let result = seed::range_f32(seed, min, max);
    trace(before, *seed, result);
    result
}

impl Decor {
    fn apply(
        &self,
        sampler: &Sampler,
        world_seed: u32,
        pos: &mut Vec3,
        rot: &mut Quat,
        scale: &mut Vec3,
        trace: Trace,
    ) {
        let mut trace = trace;
        match *self {
            Decor::Offset { min, max } => {
                let mut seed = seed_vec3(*pos, world_seed).wrapping_add(1);
                // Each `pos.c +=` is a store into a `float` field, so the product narrows once —
                // but the draws must still happen in x, y, z order regardless of the arithmetic.
                pos.x = axis_offset(pos.x, scale.x, &mut seed, min.x, max.x, &mut trace);
                pos.y = axis_offset(pos.y, scale.y, &mut seed, min.y, max.y, &mut trace);
                pos.z = axis_offset(pos.z, scale.z, &mut seed, min.z, max.z, &mut trace);
            }
            Decor::Rotate { min, max } => {
                let mut seed = seed_vec3(*pos, world_seed).wrapping_add(2);
                let x = range(&mut seed, min.x, max.x, &mut trace);
                let y = range(&mut seed, min.y, max.y, &mut trace);
                let z = range(&mut seed, min.z, max.z, &mut trace);
                *rot = Quat::euler(x, y, z).mul(*rot);
            }
            Decor::Scale { min, max } => {
                let mut seed = seed_vec3(*pos, world_seed).wrapping_add(3);
                // One draw for all three axes — a uniform scale, not three independent ones.
                let before = seed;
                let t = seed::value(&mut seed);
                trace(before, seed, t);
                let axis = |a: f32, b: f32, s: f32| (s as f64 * crate::unity::lerp(a, b, t) as f64) as f32;
                *scale = v3(
                    axis(min.x, max.x, scale.x),
                    axis(min.y, max.y, scale.y),
                    axis(min.z, max.z, scale.z),
                );
            }
            // `SlopeOffset`/`SlopeScale` gate the only two uses of `GetSlope01`. 68 of the 69
            // `DecorAlign`s in the corpus are at their defaults (zero / one); the 69th is
            // `monument/maintainables/watertreatment_pipe_access_point`, at `SlopeScale =
            // (0.2, 1, 0.2)`, which is why `PlaceWaterTreatmentPipes` needs the branch and it is
            // ported rather than asserted away.
            Decor::Align { normal: normal_alignment, gradient, slope_offset, slope_scale } => {
                let normal = sampler.get_normal(*pos);
                let offset_default = lookrotation::approx_eq(slope_offset, Vec3::default());
                let scale_default = lookrotation::approx_eq(slope_scale, v3(1.0, 1.0, 1.0));
                let up = v3(0.0, 1.0, 0.0);
                let gradient_ref = if lookrotation::approx_eq(normal, up) {
                    v3(0.0, 0.0, 1.0)
                } else {
                    normal.cross(up)
                };
                let down_slope = normal.cross(gradient_ref);

                // `TerrainHeightMap.GetSlope01(pos)` is `GetSlope(pos) * (1f / 90f)` and `GetSlope`
                // is `Vector3.Angle(Vector3.up, GetNormal(pos))` — the same `GetNormal` call as
                // above, at the same (not yet offset) `pos`, so `normal` is its result. Both
                // narrowings are single f32 operations, so the wide and narrow spellings agree.
                if !offset_default || !scale_default {
                    let slope = crate::unity::UP.angle(normal) * (1.0 / 90.0);
                    if !offset_default {
                        // Three separate `pos +=`/`-=` statements, so the accumulation rounds
                        // between them; `SlopeOffset * slope` rounds once per component first.
                        let by = slope_offset * slope;
                        *pos = *pos + gradient_ref * by.x;
                        *pos = *pos + normal * by.y;
                        *pos = *pos - down_slope * by.z;
                    }
                    if !scale_default {
                        // `rot` is still the incoming rotation — the alignment below overwrites it
                        // only after this.
                        let one = v3(1.0, 1.0, 1.0);
                        let target = one + rot.inverse().rotate(slope_scale - one);
                        let by = one.lerp(target, slope);
                        // `scale.x *= …` — three separate stores into `float` fields. Each is a
                        // single f32 multiply, so this equals the widened spelling.
                        *scale = v3(scale.x * by.x, scale.y * by.y, scale.z * by.z);
                    }
                }

                *rot = lookrotation::look_rotation_forced_up(
                    rot.rotate(v3(0.0, 0.0, 1.0)).lerp(down_slope, gradient),
                    rot.rotate(up).lerp(normal, normal_alignment),
                );
            }
            // `DecorSwim`: `pos.y = GetWaterSurface(pos, waves: false, volumes: false)`, then
            // `pos.y = 0` when that is <= `TerrainMeta.Position.y + 1`. With waves and volumes off
            // the surface reduces to `WaterMap.GetHeight(pos)`, raised to `OceanLevel` where the
            // topology says ocean — so *every* surface at or below -499 lands on exactly 0, by
            // either branch. Whether any candidate sees a river or lake surface above -499 is not
            // decidable here: the water map is not in the snapshot. TODO if one ever does — the
            // symptom is a scored `pos.y` that is neither 0 nor the terrain height.
            Decor::Swim => pos.y = 0.0,
            // `!(value > 0.5f)`, not `value <= 0.5f` — they differ only on NaN, which `Value`
            // cannot produce, but transcribe the negation as written.
            Decor::Flip { flip_forward } => {
                let mut seed = seed_vec3(*pos, world_seed).wrapping_add(4);
                let before = seed;
                let value = seed::value(&mut seed);
                trace(before, seed, value);
                if !(value > 0.5) {
                    let local = if flip_forward { v3(0.0, 0.0, 1.0) } else { v3(0.0, 1.0, 0.0) };
                    *rot = crate::unity::quat::angle_axis(180.0, rot.rotate(local)).mul(*rot);
                }
            }
            // Argument order is load-bearing twice: `Vector3.Scale(scale, Position)` scales the
            // offset by the accumulated scale, and `Quaternion.Euler(Rotation) * rot` pre-multiplies
            // — quaternion product does not commute, unlike the float ops elsewhere in this module.
            Decor::Transform { position, rotation, scale: factor } => {
                let offset = rot.rotate(crate::unity::quat::scale(*scale, position));
                pos.x += offset.x;
                pos.y += offset.y;
                pos.z += offset.z;
                *rot = Quat::euler(rotation.x, rotation.y, rotation.z).mul(*rot);
                *scale = crate::unity::quat::scale(*scale, factor);
            }
        }
    }
}

fn axis_offset(component: f32, scale: f32, seed: &mut u32, min: f32, max: f32, trace: &mut Trace) -> f32 {
    let draw = range(seed, min, max, trace);
    (component as f64 + scale as f64 * draw as f64) as f32
}

/// Reads the `decorComponents` array of `monuments.json`. Unknown `$type`s are an error rather
/// than a skip: silently dropping one would change the draw stream for every later component.
pub fn read(entries: &[Value]) -> Result<Vec<DecorComponent>, String> {
    entries
        .iter()
        .map(|entry| {
            let vec = |key: &str, fallback: Vec3| entry.get(key).and_then(Value::vec3).map(|c| v3(c[0], c[1], c[2])).unwrap_or(fallback);
            let float = |key: &str, fallback: f32| entry.get(key).and_then(Value::f32).unwrap_or(fallback);
            let kind = match entry.get("$type").and_then(Value::string) {
                Some("DecorOffset") => Decor::Offset { min: vec("MinOffset", Vec3::default()), max: vec("MaxOffset", Vec3::default()) },
                Some("DecorRotate") => Decor::Rotate { min: vec("MinRotation", v3(0.0, -180.0, 0.0)), max: vec("MaxRotation", v3(0.0, 180.0, 0.0)) },
                Some("DecorScale") => Decor::Scale { min: vec("MinScale", v3(1.0, 1.0, 1.0)), max: vec("MaxScale", v3(2.0, 2.0, 2.0)) },
                Some("DecorAlign") => Decor::Align {
                    normal: float("NormalAlignment", 1.0),
                    gradient: float("GradientAlignment", 1.0),
                    slope_offset: vec("SlopeOffset", Vec3::default()),
                    slope_scale: vec("SlopeScale", v3(1.0, 1.0, 1.0)),
                },
                Some("DecorSwim") => Decor::Swim,
                Some("DecorFlip") => Decor::Flip {
                    flip_forward: entry.get("FlipAxis").and_then(Value::string).unwrap_or("Y") == "Y",
                },
                Some("DecorTransform") => Decor::Transform {
                    position: vec("Position", Vec3::default()),
                    rotation: vec("Rotation", Vec3::default()),
                    scale: vec("Scale", v3(1.0, 1.0, 1.0)),
                },
                other => return Err(format!("unknown decor component {other:?}")),
            };
            Ok(DecorComponent { kind, is_root: matches!(entry.get("isRoot"), Some(Value::Bool(true))) })
        })
        .collect()
}

#[cfg(all(test, feature = "oracle"))]
mod tests;
