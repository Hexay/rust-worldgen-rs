//! `GenerateRoadTerrain` — order 79 at both sizes. Writes `height` and the "Road" paths.
//!
//! Two passes carve every road, then every rail, into the height map. A pass is three loops:
//!
//! 1. drop each road's nodes onto the current terrain (`GetHeight`, raised to 2 m over
//!    river/riverside topology), smoothen the y channel eight times with a topology-weighted
//!    filter, and recompute tangents;
//! 2. `AdjustTerrainHeight(1, fade)` per road, in reverse list order;
//! 3. the same per rail at a quarter of the fade.
//!
//! `fade` is `InverseLerp(2, 0, pass)` — 1 then 0.5 — and scales only the *outer* fade distance,
//! so the second pass carves a narrower skirt over the first pass's result.
//!
//! `HeightMap.Push`/`Pop` bracket each path: reads inside one `AdjustTerrainHeight` see the map as
//! it stood before that path, while writes land in a scratch copy that becomes the map at `Pop`.
//! Two cells of the same path therefore never see each other's writes, but two paths do.
//!
//! Finally every road's nodes are re-sampled onto the carved terrain, which is why the `-out`
//! snapshot's `paths.bin` differs from the `-in` one.
//!
//! Nodes over river topology raycast the river mesh colliders — see
//! [`crate::stagekit::water_colliders`].

use crate::terrain::native::RustNative;
use crate::stagekit::path::PathList;
use crate::terrain::sample::Sampler;
use crate::unity::{self, v3, Vec3};
use crate::unity::slerp;

use crate::stagekit::{StageCtx, StageOut};
use crate::stagekit::water_colliders::{self, WaterColliders};

mod carve;

#[cfg(test)]
mod tests;

use carve::Carve;

/// `SmoothenFilter`'s masks. Rail and monument ground is pinned, railside is half weight, and a
/// river bed is left almost alone so a road crossing one keeps its own profile.
const PINNED: i32 = 0x80400;
const RAILSIDE: i32 = 0x100000;
const RIVER: i32 = 0x4000;
const RIVERSIDE: i32 = 0x8000;
/// `topology & 0xC000` sends the node through the water colliders instead of the terrain.
const WATER: i32 = RIVER | RIVERSIDE;

pub(crate) fn run(ctx: &StageCtx) -> Result<StageOut, String> {
    let native = RustNative::load(ctx.dll)?;
    let noise = crate::stagekit::terrain_carve::simplex_unsigned(&native);

    let mut roads = ctx.paths_of("Road")?;
    let rails = ctx.paths_of("Rail")?;
    let water = water_colliders::from_trace(ctx)?;
    let mut carve = Carve::new(ctx.terrain, ctx.input.height.clone());

    for pass in 0..2 {
        let fade = unity::inverse_lerp(2.0, 0.0, pass as f32);
        for road in roads.iter_mut().rev() {
            resurface(&carve, ctx, road, &water);
        }
        for road in roads.iter().rev() {
            carve.adjust(&ctx.par, road, 1.0, fade, &noise);
        }
        for rail in rails.iter().rev() {
            carve.adjust(&ctx.par, rail, 1.0, fade / 4.0, &noise);
        }
    }

    {
        let sampler = sampler(&carve, ctx);
        for road in roads.iter_mut() {
            for index in 0..road.path.points.len() {
                road.path.points[index].y = sampler.get_height(road.path.points[index]);
            }
            road.path.recalculate_tangents();
        }
    }

    Ok(StageOut {
        height: Some(carve.into_height()),
        paths: vec![("Road", roads)],
        ..Default::default()
    })
}

fn sampler<'a>(carve: &'a Carve<'a>, ctx: &'a StageCtx<'a>) -> Sampler<'a> {
    Sampler {
        terrain: ctx.terrain,
        height: carve.height(),
        topology: &ctx.input.topology,
        biome: &ctx.input.biome,
        splat: &ctx.input.splat,
        placement: None,
        slerp: slerp::Model::default(),
        wide_normals: true,
        disc: Default::default(),
    }
}

/// Loop 1: nodes onto the terrain, then eight filtered smoothing iterations of the y channel.
fn resurface(carve: &Carve, ctx: &StageCtx, road: &mut PathList, water: &WaterColliders) {
    let sampler = sampler(carve, ctx);
    for index in 0..road.path.points.len() {
        let point = road.path.points[index];
        let mut height = sampler.get_height(point);
        if (sampler.get_topology(point) & WATER) != 0 {
            height = unity::max(height, water.raycast(point) + 2.0);
        }
        road.path.points[index].y = height;
    }

    // The filter reads Points[i] before SmoothenIndex writes it, and smoothing moves y only, so
    // the topology under each node — and hence its weight — is fixed for the whole call. That is
    // why the weights are precomputed rather than sampled inside `smoothen_filtered`.
    let weights: Vec<f32> =
        road.path.points.iter().map(|point| smoothen_filter(&sampler, *point)).collect();
    let filter = |_: &[Vec3], index: usize| weights[index];
    road.path.smoothen_filtered(8, v3(0.0, 1.0, 0.0), Some(&filter));
    road.path.recalculate_tangents();
}

fn smoothen_filter(sampler: &Sampler, point: Vec3) -> f32 {
    let topology = sampler.get_topology(point);
    if (topology & PINNED) != 0 {
        return 0.0;
    }
    if (topology & RAILSIDE) != 0 {
        return 0.5;
    }
    if (topology & RIVER) != 0 {
        return 0.1;
    }
    if (topology & RIVERSIDE) != 0 {
        return 0.3;
    }
    1.0
}
