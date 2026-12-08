//! `GenerateRailLift` — new in build 27148878 (order 161 @1000, between the roadside wrecks and
//! `GenerateTerrainMesh`). Lifts rail nodes that terrain pokes through, then raises embankments
//! under lifted or floating track and clamps them back to the track bed.
//!
//! Two passes, each one `Push`/`Pop`:
//! 1. **Lift** (only when some rail has a `Need`, a 1 m sample whose centre or either edge sits
//!    under the terrain by more than `Clearance`): spread each need along the path at `MaxGrade`,
//!    cap it at tunnel cells (topology 0x400) and the start of a branch, couple neighbouring rails
//!    to a common lift, add the lift to the nodes, then raise the terrain under the lifted runs
//!    (`ClampToBeds` pulls it back to the bed).
//! 2. **Fill**: wherever the track still floats more than `Clearance` above its bed, raise the
//!    terrain under it (`ClampToSlopes` bounds it to a 1:1 fill slope).
//!
//! A no-op at size 1000 (no rails): ported from the decompiled source, unverified until a 4500
//! capture. Mono float spelling — every `as f64` run below is one C# expression.

mod clamp;
mod couple;
mod runs;
#[cfg(test)]
mod tests;

use crate::runtime::par::Par;
use crate::stagekit::path::PathList;
use crate::stagekit::terrain_carve::{self, HeightMap};
use crate::stagekit::{StageCtx, StageOut};
use crate::terrain::context::Context;
use crate::terrain::native;
use crate::terrain::sample::Sampler;
use crate::unity::{ceil_to_int, inverse_lerp, lerp, max, min, slerp, smooth_step, v2, Vec2, Vec3, UP};

const CLEARANCE: f32 = 0.1;
const MAX_GRADE: f32 = 0.02;
const PLATEAU_DISTANCE: f32 = 7.5;
const SLEEPER_ZONE: f32 = 1.5;
const COUPLING_ITERATIONS: usize = 64;
const TUNNEL: i32 = 0x400;

pub(super) struct RailLift {
    rail: PathList,
    distances: Vec<f32>,
    lift: Vec<f32>,
    min: Vec2,
    max: Vec2,
    /// `(x, y, z, lift)` every metre along the rail.
    samples: Vec<[f32; 4]>,
    /// `(distance, height)`.
    needs: Vec<Vec2>,
    /// `(distance, height)`.
    caps: Vec<Vec2>,
    filled: bool,
}

/// What every helper reads besides the lifts and the height map.
pub(super) struct Env<'a> {
    input: &'a Context,
    par: &'a Par,
    topology: Sampler<'a>,
    noise: &'a dyn Fn(f32) -> f32,
}

impl Env<'_> {
    fn topology(&self, world: Vec3) -> i32 {
        self.topology.get_topology(world)
    }

    /// `TerrainMeta.HeightMap.GetHeight(Vector3)` — reads `src`.
    fn height(&self, map: &HeightMap, world: Vec3) -> f32 {
        terrain_carve::sampler(map, self.input).get_height(world)
    }
}

pub(crate) fn run(ctx: &StageCtx) -> Result<StageOut, String> {
    let rails = ctx.paths_of("Rail")?;
    let mut map = HeightMap::new(ctx.terrain, &ctx.input.height);
    if rails.is_empty() {
        return Ok(StageOut { height: Some(map.into_height()), ..Default::default() });
    }
    let native = native::RustNative::load(ctx.dll)?;
    let noise = terrain_carve::simplex_unsigned(&native);
    let env = Env {
        input: ctx.input,
        par: &ctx.par,
        topology: ctx.input.sampler(slerp::Model::default(), false),
        noise: &noise,
    };

    let mut lifts: Vec<RailLift> = rails.into_iter().map(|rail| create_lift(&env, &map, rail)).collect();
    if lifts.iter().any(|lift| !lift.needs.is_empty()) {
        lift_rails(&env, &mut map, &mut lifts);
    }
    for lift in &mut lifts {
        if lift.samples.is_empty() {
            add_samples(lift);
        }
    }
    fill_under_rails(&env, &mut map, &mut lifts);

    let rails = lifts.into_iter().map(|lift| lift.rail).collect();
    Ok(StageOut { height: Some(map.into_height()), paths: vec![("Rail", rails)], ..Default::default() })
}

fn lift_rails(env: &Env, map: &mut HeightMap, lifts: &mut [RailLift]) {
    for lift in lifts.iter_mut() {
        evaluate(lift);
    }
    let pairs = couple::find_pairs(lifts);
    for _ in 0..COUPLING_ITERATIONS {
        if !couple::couple_neighbours(&pairs, lifts) {
            break;
        }
    }
    let mut list = Vec::new();
    for lift in lifts.iter_mut() {
        apply_lift(lift);
        runs::add_runs(lift, &mut list);
    }
    let regions: Vec<_> = list.iter().map(|run| runs::create_region(map, run)).collect();
    map.push();
    runs::raise_embankments(env, map, &list);
    for lift in lifts.iter_mut() {
        add_samples(lift);
    }
    for region in &regions {
        clamp::clamp_to_beds(map, region, lifts);
    }
    map.pop();
}

fn fill_under_rails(env: &Env, map: &mut HeightMap, lifts: &mut [RailLift]) {
    let mut list = Vec::new();
    for lift in lifts.iter_mut() {
        runs::add_fills(env, map, lift, &mut list);
    }
    if list.is_empty() {
        return;
    }
    let regions: Vec<_> = list.iter().map(|run| runs::create_region(map, run)).collect();
    map.push();
    runs::raise_embankments(env, map, &list);
    for region in &regions {
        clamp::clamp_to_slopes(env, map, region, lifts);
    }
    map.pop();
}

fn create_lift(env: &Env, map: &HeightMap, rail: PathList) -> RailLift {
    let path = &rail.path;
    let count = path.points.len();
    let (mut distances, mut caps) = (vec![0.0; count], Vec::new());
    let (mut low, mut high) = (v2(f32::MAX, f32::MAX), v2(f32::MIN, f32::MIN));
    for (i, point) in path.points.iter().enumerate() {
        distances[i] = (path.length as f64 * i as f64 / (count - 1) as f64) as f32;
        low = v2(min(low.x, point.x), min(low.y, point.z));
        high = v2(max(high.x, point.x), max(high.y, point.z));
        if (env.topology(*point) & TUNNEL) != 0 {
            caps.push(v2(distances[i], 0.0));
        }
    }
    if rail.start {
        caps.push(v2(0.0, 0.0));
    }
    let mut needs = Vec::new();
    let half_width = rail.width * 0.5;
    let mut distance = 0.0f32;
    while distance <= path.length {
        let point = get_point(&rail, distance);
        let side = side(&rail, distance) * half_width;
        let highest = max(
            env.height(map, point),
            max(env.height(map, point - side), env.height(map, point + side)),
        );
        let need = highest - point.y;
        if need > CLEARANCE {
            needs.push(v2(distance, need));
        }
        distance += 1.0;
    }
    RailLift {
        lift: vec![0.0; count],
        distances,
        min: low,
        max: high,
        samples: Vec::new(),
        needs,
        caps,
        filled: false,
        rail,
    }
}

/// `Vector3.Cross(Vector3.up, path.GetTangent(d)).normalized`.
fn side(rail: &PathList, distance: f32) -> Vec3 {
    UP.cross(rail.path.get_tangent(distance, slerp::Model::default())).normalized()
}

fn evaluate(lift: &mut RailLift) {
    let count = lift.lift.len();
    let step = lift.rail.path.length / (count - 1) as f32;
    let mut top = 0.0f32;
    lift.lift.fill(0.0);
    for need in lift.needs.clone() {
        let reach = (PLATEAU_DISTANCE as f64
            + SLEEPER_ZONE as f64 * need.y as f64 / MAX_GRADE as f64) as f32;
        let last = ceil_to_int(((need.x as f64 + reach as f64) / step as f64) as f32);
        let first = floor_to_int(((need.x as f64 - reach as f64) / step as f64) as f32);
        for j in first..=last {
            if let Some(k) = wrap_index(lift, j) {
                let t = inverse_lerp(reach, PLATEAU_DISTANCE, path_distance(&lift.rail, lift.distances[k], need.x));
                lift.lift[k] = max(lift.lift[k], need.y * smooth_step(0.0, 1.0, t));
            }
        }
        top = max(top, need.y);
    }
    for cap in lift.caps.clone() {
        if cap.y >= top {
            continue;
        }
        let reach = ((top as f64 - cap.y as f64) / MAX_GRADE as f64) as f32;
        let last = ceil_to_int(((cap.x as f64 + reach as f64) / step as f64) as f32);
        let first = floor_to_int(((cap.x as f64 - reach as f64) / step as f64) as f32);
        for j in first..=last {
            if let Some(k) = wrap_index(lift, j) {
                let pd = path_distance(&lift.rail, lift.distances[k], cap.x);
                lift.lift[k] = min(lift.lift[k], (cap.y as f64 + MAX_GRADE as f64 * pd as f64) as f32);
            }
        }
    }
    if lift.rail.path.circular {
        lift.lift[count - 1] = lift.lift[0];
    }
}

/// `WrapIndex` — `None` is the C#'s `-1`.
fn wrap_index(lift: &RailLift, index: i32) -> Option<usize> {
    let count = lift.lift.len() as i32;
    if !lift.rail.path.circular {
        return (index >= 0 && index < count).then_some(index as usize);
    }
    Some(((index % (count - 1) + count - 1) % (count - 1)) as usize)
}

fn cap_at(lift: &RailLift, distance: f32) -> f32 {
    let mut lowest = f32::MAX;
    for cap in &lift.caps {
        let pd = path_distance(&lift.rail, distance, cap.x);
        lowest = min(lowest, (cap.y as f64 + MAX_GRADE as f64 * pd as f64) as f32);
    }
    lowest
}

fn lift_at(lift: &RailLift, distance: f32) -> f32 {
    let count = lift.lift.len();
    let at = (distance as f64 / lift.rail.path.length as f64 * (count - 1) as f64) as f32;
    let index = crate::unity::clamp_int(at as i32, 0, count as i32 - 2) as usize;
    lerp(lift.lift[index], lift.lift[index + 1], at - index as f32)
}

fn path_distance(rail: &PathList, a: f32, b: f32) -> f32 {
    let apart = (a - b).abs();
    if !rail.path.circular {
        return apart;
    }
    min(apart, rail.path.length - apart)
}

fn get_point(rail: &PathList, distance: f32) -> Vec3 {
    if rail.spline {
        rail.path.get_point_cubic_hermite(distance)
    } else {
        rail.path.get_point(distance)
    }
}

fn apply_lift(lift: &mut RailLift) {
    let mut lifted = false;
    for (point, &by) in lift.rail.path.points.iter_mut().zip(&lift.lift) {
        point.y += by;
        lifted |= by > 0.0;
    }
    if lifted {
        lift.rail.path.recalculate_tangents();
    }
}

fn add_samples(lift: &mut RailLift) {
    let mut distance = 0.0f32;
    while distance <= lift.rail.path.length {
        let point = get_point(&lift.rail, distance);
        let at = lift_at(lift, distance);
        lift.samples.push([point.x, point.y, point.z, at]);
        distance += 1.0;
    }
}

/// `Mathf.FloorToInt` is `(int)Math.Floor(f)`.
fn floor_to_int(value: f32) -> i32 {
    (value as f64).floor() as i32
}
