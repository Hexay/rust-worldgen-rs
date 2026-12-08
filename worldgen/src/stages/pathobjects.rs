//! `PlaceRoadObjects`, `PlacePowerlineObjects` and `PlaceRiverObjects` — one prefab walk per path.
//!
//! The three classes differ in exactly three things: which path list they claim, the order they run
//! the four spawn passes in, and whether they skip a path by `Hierarchy`. Everything else is
//! `PathList`'s own `TrimStart`/`TrimEnd`/`Spawn*`, so it lives here once.
//!
//! ## The writes are not batched
//!
//! Each spawn stamps terrain through `World.SpawnPrefab` *before* the next candidate is filtered,
//! and the filters read topology — order 156's bus stop writes Monument topology while the roadside
//! objects that follow it reject on Monument. So reads and writes interleave per object rather than
//! collecting the spawns and stamping at the end, which is what `PlaceDecorUniform` can get away
//! with. See [`crate::prefab::terrainmodifier`].
//!
//! ## Trims
//!
//! `TrimStart` walks the first quarter of the nodes for a place the start object fits and moves
//! `MinIndex` there; `TrimEnd` does the same from the far end. Every later pass reads the path
//! through those indices — `GetStartPoint`, `StartOffset`, and the clamps inside `GetPoint` — and
//! `ResetTrims` puts them back before the next stage. [`crate::stagekit::path::PathInterpolator::trim`] holds
//! them.
//!
//! ## A wrong rotation is usually a wrong position
//!
//! `SpawnObjectsNeighborAligned` turns each object to face from its previous banked candidate to
//! its next (at a run's end `next` clamps to the candidate itself), so one candidate off in x or z
//! turns both neighbours. Check positions ([`march::shoulder`]) before the trig; see
//! docs/spec/NATIVE-READING.md.

use crate::prefab::assetrules::LoadedPrefab;
use crate::prefab::terrainfootprint::Footprint;
use crate::formats::json::Value;
use crate::stagekit::path::PathList;
use crate::unity::quat::{self, Quat};
use crate::terrain::sample::Sampler;
use crate::prefab::spawnfilter::{self, SpawnFilter};
use crate::stagekit::{SpawnClaim, StageCtx, StageOut};
use crate::prefab::terrainmodifier::Maps;
use crate::prefab::terrainplacement::bake::Textures;
use crate::prefab::terrainplacement::maps::Maps as PlacementMaps;
use crate::unity::{v3, Vec3};

mod library;
mod march;
mod objects;
mod spawn;
mod walk;

pub(crate) use library::Library;

/// `PlaceRoadObjects` also skips a path whose `Hierarchy` is 2 or more — the minor roads, which get
/// no substations, bus stops or telephone poles.
pub(crate) fn road(ctx: &StageCtx) -> Result<StageOut, String> {
    run(ctx, "Road", Pass::StartEndAlongSide, true)
}

pub(crate) fn powerline(ctx: &StageCtx) -> Result<StageOut, String> {
    run(ctx, "Powerline", Pass::StartEndAlongSide, false)
}

/// The river stage runs `SpawnAlong` and `SpawnSide` **before** `SpawnEnd`, unlike the other two.
/// Each pass consumes the same seed, so the order is part of the RNG stream, not presentation.
pub(crate) fn river(ctx: &StageCtx) -> Result<StageOut, String> {
    run(ctx, "River", Pass::StartAlongSideEnd, false)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Pass {
    StartEndAlongSide,
    StartAlongSideEnd,
}

/// The state a spawn walk reads and writes: the maps, the seed, and the prefab library.
///
/// The buffers live in [`crate::prefab::terrainplacement::maps::Maps`] rather than beside it, because a
/// `TerrainPlacement` writes through that type's accessors and a second set over the same bytes is
/// how two answers diverge. The modifier applier borrows the same fields back out.
pub(crate) struct World<'a> {
    pub(crate) terrain: &'a crate::terrain::Terrain,
    pub(crate) maps: PlacementMaps<'a>,
    pub(crate) placement: Option<&'a [bool]>,
    pub(crate) textures: Textures,
    /// `TerrainFootprint` by prefab id — `SpawnObject` checks and fills it since 27148878.
    pub(crate) footprints: std::collections::HashMap<u32, Footprint>,
    pub(crate) seed: u32,
    pub(crate) world_seed: u32,
    /// Every `World.AddPrefab` this walk made, in spawn order — the placement claim. Recorded even
    /// when the stage also moves a layer: it is a second, independent oracle over the same run.
    pub(crate) spawned: Vec<crate::formats::spawns::Spawned>,
    /// The same spawns as `Serialization.AddPrefab` recorded them — see [`crate::formats::addprefab`], which
    /// is the `.map`'s side of the same call and keeps the pre-round-trip rotation.
    pub(crate) added: Vec<crate::formats::addprefab::Added>,
    /// The path being walked. `PathList.SpawnAlong` passes `this.Name` as the prefab category, so
    /// the category of a spawn *is* which path is on the stack — the driver sets this per path for
    /// the same reason the game does not have to.
    pub(crate) path_name: String,
}

impl<'a> World<'a> {
    /// A reader over the maps as they stand right now. Rebuilt per read rather than held, because
    /// the writes below take the same buffers mutably.
    pub(crate) fn sampler(&self) -> Sampler<'_> {
        Sampler {
            terrain: self.terrain,
            height: &self.maps.height,
            topology: &self.maps.topology,
            biome: &self.maps.biome,
            splat: &self.maps.splat,
            placement: self.placement,
            slerp: crate::unity::slerp::Model::default(),
            wide_normals: true,
            disc: Default::default(),
        }
    }

    /// The modifier view over the same buffers — four disjoint field borrows, no copy.
    pub(crate) fn modifier_maps(&mut self) -> Maps<'_> {
        Maps {
            terrain: self.terrain,
            height: &mut self.maps.height,
            topology: &mut self.maps.topology,
            splat: &mut self.maps.splat,
            biome: &self.maps.biome,
            // This stage does not claim the alpha map; no roadside or powerline prefab carves.
            alpha: None,
            // Nor the placement map: `self.placement` is the read-only view the samplers take, and
            // no path-object prefab carries a `TerrainPlacementBlocked`.
            placement: None,
        }
    }
}

fn run(ctx: &StageCtx, kind: &str, pass: Pass, hierarchy_gate: bool) -> Result<StageOut, String> {
    let start = objects::basics(ctx.fields.get("Start"))?;
    let end = objects::basics(ctx.fields.get("End"))?;
    let side = objects::sides(ctx.fields.get("Side"))?;
    let along = objects::paths(ctx.fields.get("Path"))?;

    let rules = ctx.asset_rules()?;
    let library = Library::new(&rules, &start, &end, &side, &along, &ctx.inputs.config)?;

    // A boundary with no `paths.json` reads as no paths, so a trace-free run would walk nothing and
    // place nothing — a silent empty answer rather than a refusal. Fall back to what the driver
    // threaded from the earlier stages, keyed on the boundary being empty rather than on a flag.
    let mut paths = ctx.paths_of(kind)?;
    let hierarchy = if !hierarchy_gate {
        std::collections::HashMap::new()
    } else if ctx.trace.join("paths.json").is_file() {
        // The run-level dump wins wherever it exists: a boundary manifest does not record the field,
        // so a path read from one carries 0 and 0 means "ring" to the gate below.
        crate::stagekit::path::dump::hierarchy_by_name(ctx.trace)?
    } else {
        paths.iter().map(|path| (path.name.clone(), path.hierarchy)).collect()
    };
    let mut world = World {
        terrain: ctx.terrain,
        maps: PlacementMaps::new(
            ctx.terrain,
            ctx.input.height.clone(),
            ctx.input.topology.clone(),
            ctx.input.biome.to_vec(),
            ctx.input.splat.clone(),
            // Not reachable here: no placement in this tier has a live alpha map, and `writes()` is
            // checked against that before the bake is even opened.
            ctx.input.alpha.clone().unwrap_or_default(),
            ctx.switches,
            ctx.debug,
        )?,
        placement: ctx.input.placement.as_deref(),
        textures: library.textures(&ctx.inputs.bakes)?,
        footprints: library.footprints(&ctx.inputs.bakes)?,
        seed: ctx.seed,
        world_seed: ctx.world_seed,
        spawned: Vec::new(),
        added: Vec::new(),
        path_name: String::new(),
    };

    for path in paths.iter_mut() {
        world.path_name.clone_from(&path.name);
        if hierarchy_gate {
            let rank = *hierarchy.get(&path.name).ok_or_else(|| {
                format!("{} has no hierarchy in the run-level paths.json", path.name)
            })?;
            if rank >= 2 {
                continue;
            }
        }
        for object in &start {
            walk::trim_start(&mut world, path, object, library.get(&object.folder));
        }
        for object in &end {
            walk::trim_end(&mut world, path, object, library.get(&object.folder));
        }

        let spawn_start = |world: &mut World, path: &PathList| {
            for object in &start {
                walk::spawn_start(world, path, object, library.get(&object.folder));
            }
        };
        let spawn_end = |world: &mut World, path: &PathList| {
            for object in &end {
                walk::spawn_end(world, path, object, library.get(&object.folder));
            }
        };
        let spawn_along = |world: &mut World, path: &PathList| {
            for object in &along {
                march::spawn_along(world, path, object, library.get(&object.folder));
            }
        };
        let spawn_side = |world: &mut World, path: &PathList| {
            for object in &side {
                march::spawn_side(world, path, object, library.get(&object.folder));
            }
        };

        match pass {
            Pass::StartEndAlongSide => {
                spawn_start(&mut world, path);
                spawn_end(&mut world, path);
                spawn_along(&mut world, path);
                spawn_side(&mut world, path);
            }
            Pass::StartAlongSideEnd => {
                spawn_start(&mut world, path);
                spawn_along(&mut world, path);
                spawn_side(&mut world, path);
                spawn_end(&mut world, path);
            }
        }
        path.path.reset_trims();
    }

    Ok(StageOut {
        height: Some(world.maps.height),
        topology: Some(world.maps.topology),
        splat: Some(world.maps.splat),
        prefabs: Some(SpawnClaim { folders: library.folders(), spawned: world.spawned }),
        added: world.added,
        ..Default::default()
    })
}

/// `PathList`'s other two static rotations; `rot90` is [`quat::rot90`].
pub(crate) fn rot180() -> Quat {
    quat::Quat::euler(0.0, 180.0, 0.0)
}

pub(crate) fn rot270() -> Quat {
    quat::Quat::euler(0.0, 270.0, 0.0)
}

/// `placements` — centre, then the two sides. The index also picks the rotation: slot 2 faces back.
pub(crate) const PLACEMENTS: [f32; 3] = [0.0, -1.0, 1.0];

pub(crate) fn filter_of(value: Option<&Value>) -> Result<SpawnFilter, String> {
    spawnfilter::read(value)
}

pub(crate) fn scale_of(prefab: &LoadedPrefab) -> Vec3 {
    v3(prefab.local_scale[0], prefab.local_scale[1], prefab.local_scale[2])
}

#[cfg(test)]
mod tests;
