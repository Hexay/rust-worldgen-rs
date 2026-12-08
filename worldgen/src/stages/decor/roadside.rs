//! `PlaceDecorRoadside.Process` — decor stepped along the roads, one prefab pick per step, tried on
//! both sides with dithered attempts until one lands.
//!
//! Build 25129933 rebased `PlaceWaterTreatmentPipes` onto this class (it was a `PlaceDecorUniform`
//! grid walk on 287, which [`crate::stages::decor::uniform::run_with`] answers for). It is the only subclass in
//! the scene: `ShouldPlace` gates the stage on a water treatment plant, `IsValidLocation` on the
//! `PreventBuildingMonumentTag` volumes.
//!
//! What the C# does that is easy to miss:
//!
//! - Every step draws `Range(0, 2)` for the first side and `GetRandom` for the prefab, and every
//!   attempt draws BOTH dithers, even after a placement — `if (!flag)` guards only the evaluation.
//! - `vector3.x += vector2.x * num11 + normalized.x * num9` is one double expression narrowed at
//!   the store; see `mono-narrows-at-locals`.
//! - `World.AddPrefab` writes the maps before the next step reads them, as in
//!   [`crate::stages::decor::uniform`].
//! - Build 27148878 added `CheckTerrainFootprint` after `IsValidLocation` and `FillTerrainFootprint`
//!   ahead of `World.AddPrefab`; `watertreatment_pipe_access_point` carries one.

use crate::prefab::assetrules::LoadedPrefab;
use crate::prefab::terrainfootprint::{Footprint, HeightMap};
use crate::terrain::context::Context;
use crate::formats::json::Value;
use crate::stagekit::path::PathList;
use crate::unity::quat::Quat;
use crate::math::seed;
use crate::unity::slerp;
use crate::prefab::spawnfilter::SpawnFilter;
use crate::prefab::terrainanchor::{self, AnchorMode};
use crate::unity::{v3, Vec3};

use crate::stagekit::StageCtx;

/// `PlaceDecorRoadside.RoadMode`.
#[derive(Clone, Copy, Debug)]
pub(crate) enum RoadMode {
    SideRoadOrRingRoad,
    SideRoad,
    RingRoad,
    SideRoadOrDesireTrail,
    DesireTrail,
    AnyRoadOrTrail,
}

impl RoadMode {
    fn parse(name: Option<&str>) -> Result<RoadMode, String> {
        Ok(match name {
            Some("SideRoadOrRingRoad") => RoadMode::SideRoadOrRingRoad,
            Some("SideRoad") => RoadMode::SideRoad,
            Some("RingRoad") => RoadMode::RingRoad,
            Some("SideRoadOrDesireTrail") => RoadMode::SideRoadOrDesireTrail,
            Some("DesireTrail") => RoadMode::DesireTrail,
            Some("AnyRoadOrTrail") => RoadMode::AnyRoadOrTrail,
            other => return Err(format!("RoadType {other:?} is not a PlaceDecorRoadside.RoadMode")),
        })
    }

    /// `IsValidRoad`.
    fn accepts(self, hierarchy: i32) -> bool {
        match self {
            RoadMode::SideRoadOrRingRoad => hierarchy == 0 || hierarchy == 1,
            RoadMode::SideRoad => hierarchy == 1,
            RoadMode::RingRoad => hierarchy == 0,
            RoadMode::SideRoadOrDesireTrail => hierarchy == 1 || hierarchy == 2,
            RoadMode::DesireTrail => hierarchy == 2,
            RoadMode::AnyRoadOrTrail => hierarchy <= 2,
        }
    }
}

pub(crate) struct Instance {
    pub(crate) filter: SpawnFilter,
    pub(crate) anchor_mode: AnchorMode,
    pub(crate) road_mode: RoadMode,
    pub(crate) distance: f32,
    pub(crate) side_offset: f32,
    pub(crate) max_slope: f32,
    pub(crate) dithering: f32,
    pub(crate) attempts: i32,
}

impl Instance {
    /// `None` when the record is not a `PlaceDecorRoadside` — a pre-25129933 capture of a subclass.
    pub(crate) fn read(fields: &Value) -> Result<Option<Instance>, String> {
        let Some(road_type) = fields.get("RoadType") else { return Ok(None) };
        let number = |name: &str| {
            fields.get(name).and_then(Value::f32).ok_or_else(|| format!("stage record has no {name}"))
        };
        Ok(Some(Instance {
            filter: crate::prefab::spawnfilter::read(fields.get("Filter"))?,
            anchor_mode: AnchorMode::parse(fields.get("AnchorMode").and_then(Value::string))?,
            road_mode: RoadMode::parse(road_type.string())?,
            distance: number("Distance")?,
            side_offset: number("SideOffset")?,
            max_slope: number("MaxSlope")?,
            dithering: number("Dithering")?,
            // `[Min(1f)]` is an inspector clamp only; the loop runs whatever was serialised.
            attempts: number("PlacementAttempts")? as i32,
        }))
    }
}

pub(crate) struct Placed {
    pub(crate) prefab: usize,
    pub(crate) pos: Vec3,
    pub(crate) rot: Quat,
    pub(crate) scale: Vec3,
}

/// The walk over every eligible road, in `TerrainMeta.Path.Roads` order.
///
/// `is_valid` is `IsValidLocation`; `footprints` is aligned with `prefabs`; `context` is written
/// as each placement lands.
#[allow(clippy::too_many_arguments)]
pub(crate) fn place(
    context: &mut Context,
    instance: &Instance,
    roads: &[PathList],
    prefabs: &[LoadedPrefab],
    footprints: &[Option<Footprint>],
    mut seed: u32,
    world_seed: u32,
    is_valid: &dyn Fn(Vec3) -> bool,
) -> Vec<Placed> {
    let mut placed = Vec::new();
    let rot90 = crate::unity::quat::rot90();
    let dither = instance.dithering;
    for road in roads.iter().filter(|road| instance.road_mode.accepts(road.hierarchy)) {
        let path = &road.path;
        let reach = road.width * 0.5 + instance.side_offset;
        let step = instance.distance * 0.25;
        let from = path.start_offset() + step;
        let to = (f64::from(path.length) - f64::from(path.end_offset()) - f64::from(step)) as f32;
        let mut at = from;
        while at <= to {
            let point = if road.spline { path.get_point_cubic_hermite(at) } else { path.get_point(at) };
            let along = path.get_tangent(at, slerp::Model::default()).xz3d().normalized();
            let across = rot90.rotate(along);
            let first_side = seed::range_i32(&mut seed, 0, 2);
            let index = seed::range_i32(&mut seed, 0, prefabs.len() as i32) as usize;
            let prefab = &prefabs[index];
            let [x, y, z, w] = prefab.local_rotation;
            let rotation = crate::unity::quat::quat(x, y, z, w);
            let mut done = false;
            for side in 0..2 {
                let sign = if (first_side + side) % 2 != 0 { 1.0f32 } else { -1.0 };
                for _ in 0..instance.attempts {
                    let along_jitter = seed::range_f32(&mut seed, -dither, dither);
                    let out_jitter = seed::range_f32(&mut seed, -dither, dither).abs();
                    if done {
                        continue;
                    }
                    let offset = (reach + out_jitter) * sign;
                    let shift = |base: f32, a: f32, b: f32| {
                        (f64::from(base) + (f64::from(a) * f64::from(offset) + f64::from(b) * f64::from(along_jitter)))
                            as f32
                    };
                    let mut position = point;
                    position.x = shift(point.x, across.x, along.x);
                    position.z = shift(point.z, across.z, along.z);
                    position.y = context.sampler(slerp::Model::default(), true).get_height(position);
                    let footprint = footprints.get(index).and_then(Option::as_ref);
                    if let Some(spawn) =
                        try_place(context, instance, prefab, footprint, world_seed, position, rotation, is_valid)
                    {
                        if let Some(footprint) = footprint {
                            footprint.fill(&context.terrain, &mut context.height, spawn.0, spawn.1, spawn.2);
                        }
                        crate::stagekit::placer::spawn_prefab(context, &prefab.modifiers, spawn.0, spawn.1, spawn.2);
                        placed.push(Placed { prefab: index, pos: spawn.0, rot: spawn.1, scale: spawn.2 });
                        done = true;
                    }
                }
            }
            at += step;
        }
    }
    placed
}

/// `TryPlace` — the gates in the C#'s order, each a plain reject. The caller does the
/// `FillTerrainFootprint` that follows a pass.
#[allow(clippy::too_many_arguments)]
fn try_place(
    context: &Context,
    instance: &Instance,
    prefab: &LoadedPrefab,
    footprint: Option<&Footprint>,
    world_seed: u32,
    position: Vec3,
    rotation: Quat,
    is_valid: &dyn Fn(Vec3) -> bool,
) -> Option<(Vec3, Quat, Vec3)> {
    let sampler = context.sampler(slerp::Model::default(), true);
    let mut pos = position;
    let mut rot = rotation;
    let [sx, sy, sz] = prefab.local_scale;
    let mut scale = v3(sx, sy, sz);
    let factor =
        instance.filter.factor(&sampler, sampler.normalize_x(pos.x), sampler.normalize_z(pos.z), true, 0.0);
    if factor == 0.0 {
        return None;
    }
    crate::prefab::decor_component::apply(&prefab.decor, &sampler, world_seed, &mut pos, &mut rot, &mut scale, &mut crate::prefab::decor_component::no_trace());
    if !terrainanchor::apply_mode(&prefab.anchors, &sampler, Some(&instance.filter), instance.anchor_mode, &mut pos, rot, scale) {
        return None;
    }
    // ApplyTerrainChecks, ApplyWaterChecks and ApplyEnvironmentVolumeChecks: `load_folder` refuses
    // any prefab carrying one, so each is a constant pass here.
    if sampler.get_slope_norm(sampler.normalize_x(pos.x), sampler.normalize_z(pos.z)) > instance.max_slope {
        return None;
    }
    if !is_valid(pos) {
        return None;
    }
    if let Some(footprint) = footprint {
        let map = HeightMap { terrain: &context.terrain, height: &context.height };
        if !footprint.check(&map, pos, rot, scale) {
            return None;
        }
    }
    Some((pos, rot, scale))
}

/// The stage's inputs, the walk, and the claim.
pub(crate) fn run(
    ctx: &StageCtx,
    instance: &Instance,
    is_valid: &dyn Fn(Vec3) -> bool,
) -> Result<crate::stagekit::StageOut, String> {
    let folder = crate::stagekit::placer::resource_folder(ctx.fields)?;
    let rules = ctx.asset_rules()?;
    let config = &ctx.inputs.config;
    let prefabs =
        crate::prefab::assetrules::load_folder(&rules, folder, true, &["terrainAnchors", "decorComponents"], config)?;
    if prefabs.is_empty() {
        if config.filters_prefabs() {
            crate::say!("  every prefab in {folder} is filtered out");
            return Ok(crate::stagekit::unchanged(ctx));
        }
        return Err(format!("empty decor folder: {folder}"));
    }
    let footprints = crate::stagekit::placer::footprints(ctx, prefabs.iter().map(|p| p.name.as_str()))?;
    let roads = ctx.paths_of("Road")?;
    let mut context = crate::stagekit::boundary(ctx);
    let placed = place(&mut context, instance, &roads, &prefabs, &footprints, ctx.seed, ctx.world_seed, is_valid);
    crate::say!("  {} prefabs from {folder}, {} roads, {} placed", prefabs.len(), roads.len(), placed.len());
    if ctx.debug.decor_roadside_probe {
        for p in &placed {
            crate::say!("  PLACED {} {} {}", p.pos.x, p.pos.y, p.pos.z);
        }
    }
    Ok(crate::stagekit::StageOut {
        height: Some(context.height),
        topology: Some(context.topology),
        splat: Some(context.splat),
        added: placed
            .iter()
            .map(|p| crate::formats::addprefab::Added::new("Decor", prefabs[p.prefab].id, p.pos, p.rot, p.scale))
            .collect(),
        ..Default::default()
    })
}
