//! `GenerateRailRing` — order 47 at both sizes, "Rail Ring".
//!
//! One closed loop of track around the map, A*-routed corner to corner over a costmap derived from
//! slope, topology and the placement map. It is a no-op below `MinWorldSize` (4250) and when
//! `WorldConfig.AboveGroundRails` is off.
//!
//! The stage's `seedIn` is never read: `CreateRailCostmap` takes `ref seed` and does not draw, and
//! the ring geometry is fixed at `res/4`. Rails are the one ring that also pushes: every
//! `TerrainPathConnect` of type `Rail` on an already-placed monument becomes a hard 10-cell
//! exclusion, which is how the ring is kept clear of the trainyard's own sidings.

pub(crate) mod costmap;
pub(crate) mod driver;

#[cfg(test)]
mod tests;

use crate::formats::json::Value;
use crate::stagekit::path::{PathInterpolator, PathList};
use crate::stagekit::pathfinder::{self, PathFinder};
use crate::stagekit::{StageCtx, StageOut};
use crate::unity::{max, v3, Vec3};

/// The only `InfrastructureType.Rail` connects in the game: two on `trainyard_1`, as local
/// positions on the prefab root. Prefab data, not per-seed, so it is a constant here rather than a
/// per-trace input.
///
/// UNVERIFIED: no trace exercises the push path. `$localPosition` is the *immediate parent's*
/// frame, so a nested connect would need the intermediate transforms, and any other rail-carrying
/// prefab would find nothing here.
const RAIL_CONNECTS: [(&str, &[Vec3]); 1] = [(
    "monument/large/trainyard_1.prefab",
    &[
        Vec3 { x: -7.75, y: -0.025, z: 108.75 },
        Vec3 { x: -7.75, y: -0.025, z: -104.625 },
    ],
)];

pub(crate) fn run(ctx: &StageCtx) -> Result<StageOut, String> {
    let mut placement = ctx
        .input
        .placement
        .clone()
        .unwrap_or_else(|| vec![false; ctx.terrain.splat_len()]);
    let min_world_size =
        ctx.fields.get("MinWorldSize").and_then(Value::i64).unwrap_or(4250) as u32;

    if ctx.inputs.config.above_ground_rails && ctx.terrain.size >= min_world_size {
        let sampler = ctx.input.sampler(crate::unity::slerp::Model::default(), true);
        let mut finder = PathFinder::new(
            costmap::rail(&sampler),
            costmap::resolution(ctx.terrain.size),
        );

        for connect in rail_connect_points(ctx)? {
            let point = pathfinder::grid_point(&sampler, connect, finder.resolution());
            finder.push_points_additional.push(point);
        }
        // `PushMultiplier == int.MaxValue` makes the falloff a hard mask rather than a cost: any
        // cell within `PushDistance` of a connect is unwalkable outright.
        if !finder.push_points_additional.is_empty() {
            finder.push_distance = 10;
            finder.push_multiplier = i32::MAX;
        }

        if let Some(points) =
            driver::build(&mut finder, ctx.terrain.size, PathFinder::is_walkable_with_neighbours)
        {
            let nodes = world_positions(&sampler, &points, finder.resolution());
            if nodes.len() >= 2 {
                let mut list = rail(nodes);
                list.path.smoothen(32, v3(1.0, 0.0, 1.0));
                list.path.smoothen(64, v3(0.0, 1.0, 0.0));
                list.path.resample(7.5);
                list.path.recalculate_tangents();
                list.adjust_placement_map(
                    20.0,
                    ctx.terrain,
                    crate::unity::slerp::Model::default(),
                    &mut placement,
                );
                return Ok(StageOut {
                    placement: Some(placement),
                    paths: vec![("Rail", vec![list])],
                    // `ProcgenStartNode` — the cell chain, not the resampled polyline, because a
                    // polyline does not determine the cells it came from. `GenerateRailLayout`'s
                    // spurs target these; without them it builds no rails.
                    procgen: vec![(
                        "Rail 0".to_string(),
                        points.iter().map(|p| [p.x, p.y]).collect(),
                    )],
                    ..Default::default()
                });
            }
        }
    }

    Ok(StageOut { placement: Some(placement), paths: vec![("Rail", Vec::new())], ..Default::default() })
}

/// `node.point` to a world position: cell centre, denormalised, with the height clamped to 1 m so
/// the track never dips below sea level.
pub(crate) fn world_positions(
    sampler: &crate::terrain::sample::Sampler,
    points: &[pathfinder::Point],
    res: i32,
) -> Vec<Vec3> {
    points
        .iter()
        .map(|p| {
            let norm_x = ((p.x as f64 + 0.5) / res as f64) as f32;
            let norm_z = ((p.y as f64 + 0.5) / res as f64) as f32;
            let terrain = sampler.terrain;
            let x = crate::terrain::sample::denormalize_x(terrain, norm_x);
            let z = crate::terrain::sample::denormalize_z(terrain, norm_z);
            v3(x, max(sampler.get_height_norm(norm_x, norm_z), 1.0), z)
        })
        .collect()
}

/// `transform.position` of every rail connect on every monument placed so far. The monument's own
/// transform comes from the `-in` snapshot's `landmarks.json`; the child offsets are [`RAIL_CONNECTS`].
fn rail_connect_points(ctx: &StageCtx) -> Result<Vec<Vec3>, String> {
    let path = ctx.input_dir.join("landmarks.json");
    if !path.is_file() {
        return from_spawns(ctx);
    }
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let root = crate::formats::json::parse(&text).map_err(|e| format!("{}: {e}", path.display()))?;

    let mut points = Vec::new();
    for entry in root.get("monuments").map(Value::array).unwrap_or_default() {
        let name = entry.get("name").and_then(Value::string).unwrap_or_default();
        let Some((_, locals)) = RAIL_CONNECTS.iter().find(|(tail, _)| name.ends_with(tail)) else {
            continue;
        };
        let vec3 = |key: &str, fallback: [f32; 3]| {
            entry.get(key).and_then(Value::vec3).map(|c| v3(c[0], c[1], c[2])).unwrap_or(v3(
                fallback[0],
                fallback[1],
                fallback[2],
            ))
        };
        let position = vec3("position", [0.0; 3]);
        let scale = vec3("scale", [1.0; 3]);
        let rotation = entry.get("rotation").ok_or("monument entry has no rotation")?;
        let at = |i: usize, name: &str| {
            rotation
                .array()
                .get(i)
                .and_then(Value::f32)
                .or_else(|| rotation.get(name).and_then(Value::f32))
                .unwrap_or(if name == "w" { 1.0 } else { 0.0 })
        };
        let rotation =
            crate::unity::quat::quat(at(0, "x"), at(1, "y"), at(2, "z"), at(3, "w"));
        // `Transform.TransformPoint` — scale, rotate, translate.
        for local in *locals {
            points.push(position + rotation.rotate(crate::unity::quat::scale(scale, *local)));
        }
    }
    Ok(points)
}

/// The same connects derived from this run's own `AddPrefab` calls, for a walk with no capture to
/// read — the `connects::read` fork, same reason and same shape.
///
/// Prefers the quaternion `AddPrefab` was handed over rebuilding one from the euler: the placed
/// `Transform` keeps it, and a round trip through three degrees would lose what the push reads.
fn from_spawns(ctx: &StageCtx) -> Result<Vec<Vec3>, String> {
    if ctx.spawns.is_empty() {
        return Ok(Vec::new());
    }
    let rules = ctx.asset_rules()?;
    let mut points = Vec::new();
    for spawn in ctx.spawns.iter().filter(|spawn| spawn.category == "Monument") {
        let Some(prefab) = rules.by_id(spawn.id) else { continue };
        let Some((_, locals)) = RAIL_CONNECTS.iter().find(|(tail, _)| prefab.name.ends_with(tail))
        else {
            continue;
        };
        let rotation = spawn.rotation.unwrap_or_else(|| {
            crate::unity::quat::Quat::euler(spawn.euler.x, spawn.euler.y, spawn.euler.z)
        });
        crate::runtime::degraded::note(
            "landmarks.json",
            "the rail connects of the monuments placed so far",
            "the push exclusions are derived from this run's own AddPrefab calls rather than read \
             back from the game's placed instances",
            "run against a trace that carries landmarks.json; there is nothing to re-capture for a \
             world the game has never generated",
        );
        for local in *locals {
            points.push(spawn.position + rotation.rotate(crate::unity::quat::scale(spawn.scale, *local)));
        }
    }
    Ok(points)
}

/// The `PathList` field block, transcribed from the stage's tail.
fn rail(nodes: Vec<Vec3>) -> PathList {
    PathList {
        name: "Rail 0".into(),
        path: PathInterpolator::new(nodes),
        spline: true,
        start: false,
        end: false,
        width: 4.0,
        inner_padding: 1.0,
        outer_padding: 1.0,
        inner_fade: 1.0,
        outer_fade: 32.0,
        random_scale: 1.0,
        mesh_offset: 0.0,
        terrain_offset: -0.125,
        splat: 128,
        topology: 524288,
        // GenerateRailRing names no Hierarchy — unlike GenerateRailLayout, which sets 1.
        hierarchy: 0,
    }
}
