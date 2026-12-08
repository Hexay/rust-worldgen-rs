//! `GenerateRoadRing` — order 67 at both sizes, "Road Ring".
//!
//! Structurally identical to [`crate::stages::rail::ring`], which owns the shared machinery. Four
//! differences, all of them data: a road costmap (which *does* draw from the seed, once per cell),
//! `IsWalkable` instead of `IsWalkableWithNeighbours`, no push points, and a different `PathList`
//! block with a 4/16 smoothen and a 24 m placement width.
//!
//! Also a no-op below `MinWorldSize` (4000), so size 1000 proves nothing here either, and when
//! `WorldConfig.MainRoads` is off.

#[cfg(test)]
mod tests;

use crate::stages::rail::ring::{costmap, driver, world_positions};
use crate::formats::json::Value;
use crate::stagekit::path::{PathInterpolator, PathList};
use crate::stagekit::pathfinder::PathFinder;
use crate::stagekit::{StageCtx, StageOut};
use crate::unity::{v3, Vec3};

pub(crate) fn run(ctx: &StageCtx) -> Result<StageOut, String> {
    let mut placement = ctx
        .input
        .placement
        .clone()
        .unwrap_or_else(|| vec![false; ctx.terrain.splat_len()]);
    let min_world_size =
        ctx.fields.get("MinWorldSize").and_then(Value::i64).unwrap_or(4000) as u32;

    if ctx.inputs.config.main_roads && ctx.terrain.size >= min_world_size {
        let sampler = ctx.input.sampler(crate::unity::slerp::Model::default(), true);
        // `Process(uint seed)` takes the seed by value and hands it to the costmap by reference;
        // nothing after the costmap draws, so `seedOut == seedIn` in the trace as expected.
        let mut seed = ctx.seed;
        let mut finder = PathFinder::new(
            costmap::road(&sampler, ctx.terrain.size, &mut seed, false),
            costmap::resolution(ctx.terrain.size),
        );

        if let Some(points) = driver::build(&mut finder, ctx.terrain.size, PathFinder::is_walkable) {
            let nodes = world_positions(&sampler, &points, finder.resolution());
            if nodes.len() >= 2 {
                let mut list = road(nodes);
                list.path.smoothen(4, v3(1.0, 0.0, 1.0));
                list.path.smoothen(16, v3(0.0, 1.0, 0.0));
                list.path.resample(7.5);
                list.path.recalculate_tangents();
                list.adjust_placement_map(
                    24.0,
                    ctx.terrain,
                    crate::unity::slerp::Model::default(),
                    &mut placement,
                );
                // The cells the route was built from, before smoothing and resampling destroy the
                // grid. `GeneratePowerlineLayout` seeds from the ring's chain and cannot rebuild it
                // from the finished spline.
                let procgen =
                    vec![(list.name.clone(), points.iter().map(|p| [p.x, p.y]).collect())];
                return Ok(StageOut {
                    placement: Some(placement),
                    paths: vec![("Road", vec![list])],
                    procgen,
                    ..Default::default()
                });
            }
        }
    }

    Ok(StageOut { placement: Some(placement), paths: vec![("Road", Vec::new())], ..Default::default() })
}

fn road(nodes: Vec<Vec3>) -> PathList {
    PathList {
        name: "Road 0".into(),
        path: PathInterpolator::new(nodes),
        spline: true,
        start: false,
        end: false,
        width: 12.0,
        inner_padding: 1.0,
        outer_padding: 1.0,
        inner_fade: 1.0,
        outer_fade: 8.0,
        random_scale: 0.75,
        mesh_offset: 0.0,
        terrain_offset: -0.125,
        splat: 128,
        topology: 2048,
        // The ring is hierarchy 0 by omission in GenerateRoadRing, which is also what
        // PlaceRoadObjects' "< 2" gate wants it to be.
        hierarchy: 0,
    }
}
