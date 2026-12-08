//! `AddToHeightMap.Process` — the height half of `ProcessProceduralObjects`.
//!
//! <!-- spec: Assembly-CSharp/AddToHeightMap#Apply -->
//! ```csharp
//! Collider component = GetComponent<Collider>();
//! Bounds bounds = component.bounds;
//! int num  = TerrainMeta.HeightMap.Index(TerrainMeta.NormalizeX(bounds.min.x));
//! int num2 = TerrainMeta.HeightMap.Index(TerrainMeta.NormalizeX(bounds.max.x));
//! int num3 = TerrainMeta.HeightMap.Index(TerrainMeta.NormalizeZ(bounds.min.z));
//! int num4 = TerrainMeta.HeightMap.Index(TerrainMeta.NormalizeZ(bounds.max.z));
//! for (int i = num3; i <= num4; i++) {
//!     float normZ = TerrainMeta.HeightMap.Coordinate(i);
//!     for (int j = num; j <= num2; j++) {
//!         float normX = TerrainMeta.HeightMap.Coordinate(j);
//!         Vector3 origin = new Vector3(TerrainMeta.DenormalizeX(normX), bounds.max.y,
//!                                      TerrainMeta.DenormalizeZ(normZ));
//!         Ray ray = new Ray(origin, Vector3.down);
//!         bool flag = component.Raycast(ray, out var hitInfo, bounds.size.y);
//!         float height = (flag ? TerrainMeta.NormalizeY(hitInfo.point.y) : 0f);
//!         if (flag) {
//!             float height2 = TerrainMeta.HeightMap.GetHeight01(j, i);
//!             if (height > height2) TerrainMeta.HeightMap.SetHeight(j, i, height);
//!         }
//!     }
//! }
//! ```
//!
//! `Process` calls `Apply()` with `useTerrainSamplingSettings` defaulted to `false`, so the raycast
//! branch is the one that runs and `TrySampleColliderHeight01` is dead here.
//!
//! # Three inputs, three separate claims
//!
//! The port splits this deliberately, because a layer diff scores only their composition:
//!
//! 1. the **cell rectangle**, from `Collider.bounds` — the AABB of the collider's local box through
//!    the world matrix ([`crate::unity::physx::actor_bounds`], measured to one ulp).
//! 2. the **raycast**, [`crate::unity::physx::raycast::cast_mode`] — PhysX's own composition. It
//!    agrees with the game on every hit/miss; the residual last-ulp differences quantise away in the
//!    `i16` store. It depends on the composed pose — a matrix-derived pose is measurably worse.
//! 3. the **write**, which is `max` — so the order the objects run in cannot change this layer.
//!
//! The water half does read it, so the objects still run in `WorldSetup.ProceduralObjects` order —
//! see [`super::registration`].

use super::spawned::{collider_bounds, place, set_bounds, Placed, Spawn};
use crate::formats::bake::height_maps::Library;
use crate::unity::matrix::Matrix4x4;
use crate::unity::physx::{self, raycast, Object};
use crate::unity::quat::Quat;
use crate::stagekit::StageCtx;
use crate::unity::v3;

mod cast;
use cast::{apply_hits, cast_rays, Cast};

/// What one run of the height half did, for the stage's report.
#[derive(Default)]
pub(crate) struct Report {
    /// Spawns whose prefab carries at least one `AddToHeightMap`.
    pub(crate) prefabs: usize,
    pub(crate) objects: usize,
    /// Of those, the ones a mesh stage built rather than a placed prefab carried.
    pub(crate) runtime: usize,
    pub(crate) cells: u64,
    pub(crate) raised: u64,
    /// Spawn ids `assetrules` could not name. Recorded rather than ignored: a prefab that silently
    /// resolves to no objects is a height residual with nothing pointing at its cause.
    pub(crate) unnamed: Vec<u32>,
    /// The composed pose against the composed matrix, as a worst absolute element difference.
    ///
    /// The pose and the matrix are two spellings of one transform, and only the matrix is validated
    /// — its corners reproduce `Collider.bounds` to one ulp. So recomposing a matrix from the pose
    /// and diffing it against that one is a capture-free oracle for the pose.
    ///
    /// **It is a BOUND, not an equality.** The pose accumulates rotate-and-add per level where the
    /// matrix takes a 4x4 product, so a few ulps (~1e-5) is expected; a wrong chain shows up as metres.
    pub(crate) pose_error: f32,
    /// Cells to narrate — `Debug::height_watch`, see [`watched`].
    pub(crate) watch: Vec<(i32, i32)>,
    /// Print each object's world AABB and pose error — set by `Debug::procobj_dump`.
    pub(crate) dump_boxes: bool,
}

impl Report {
    pub(super) fn for_run(ctx: &StageCtx) -> Report {
        Report {
            watch: watched(ctx.debug.height_watch.as_deref()),
            dump_boxes: ctx.debug.procobj_dump.is_some(),
            ..Report::default()
        }
    }
}

/// A mesh stage's chunk as the collider PhysX holds, counted and recorded.
pub(super) fn chunk(placed: &physx::Placed, dump: &mut super::replay::Dump, report: &mut Report) -> Option<Object> {
    let (lo, hi) = placed.local_box()?;
    let mut collider = Object {
        index: -1,
        name: placed.name.to_string(),
        collider: physx::Collider::Mesh,
        position: placed.position,
        // Exactly right here rather than a placeholder: a chunk's GameObject carries only
        // `transform.position` and its mesh is already relative to it, so the actor pose PhysX
        // holds really is a translation with no rotation and unit scale. See `physx::Placed`.
        rotation: Quat { x: 0.0, y: 0.0, z: 0.0, w: 1.0 },
        scale: v3(1.0, 1.0, 1.0),
        // Capture-only diagnostics — a generated world has no `procobj-scales.bin` to read them
        // from, and nothing on the stage path consults them.
        exact_scale: None,
        local_to_world: placed.local_to_world(),
        world_to_local: placed.world_to_local(),
        bounds: (lo, hi),
        bounds_size: Default::default(),
        vertices: placed.vertices.clone(),
        indices: placed.indices.clone(),
    };
    let bounds = collider_bounds(&collider)?;
    set_bounds(&mut collider, bounds);
    let (min, max) = collider.bounds;
    dump.push(&collider, lo, hi, None, &[]);
    report.objects += 1;
    report.runtime += 1;
    if report.dump_boxes {
        crate::say!("  PROCOBJ_BOX mesh {} {} {} {} {} 0", placed.name.replace(' ', "_"), min.x, min.z, max.x, max.z);
    }
    Some(collider)
}

/// One prefab `AddToHeightMap` under its spawn, posed and recorded, ready to cast.
pub(super) fn place_object(
    library: &Library,
    spawn: &Spawn,
    prefab: &str,
    object: &crate::formats::bake::height_maps::Object,
    dump: &mut super::replay::Dump,
    report: &mut Report,
) -> Option<Object> {
    let Placed { collider, lo, hi, rows, levels, .. } = place(library, spawn, object)?;
    let (min, max) = collider.bounds;
    dump.push(&collider, lo, hi, Some(spawn.root), &levels);
    report.objects += 1;
    let error = pose_error(&collider, &rows);
    report.pose_error = report.pose_error.max(error);
    if report.dump_boxes {
        crate::say!(
            "  PROCOBJ_BOX {} {} {} {} {} {} {:e}",
            prefab.rsplit('/').next().unwrap_or(prefab).replace(' ', "_"),
            object.name.replace(' ', "_"),
            min.x, min.z, max.x, max.z, error
        );
    }
    Some(collider)
}

/// Objects cast per parallel round — bounds the meshes held at once, since each object owns a copy.
pub(super) const BATCH: usize = 512;

/// Queues one object for the next parallel cast, casting the batch once it is full.
///
/// `height` is the `i16` layer, and `GetHeight01`/`SetHeight` are its `Short2Float`/`Float2Short`
/// ends — so the comparison happens in normalised floats and the store quantises, which is why the
/// raycast's last-ulp disagreements mostly do not reach the layer.
pub(super) fn queue(ctx: &StageCtx, pending: &mut Vec<Object>, collider: Object, height: &mut [i16], report: &mut Report) {
    pending.push(collider);
    if pending.len() == BATCH {
        flush(ctx, pending, height, report);
    }
}

/// Casts every pending object's rays concurrently, then writes their hits serially in push order —
/// the serial stage's result exactly, see [`cast`]. A watched run stays serial so its narration
/// keeps object order.
pub(super) fn flush(ctx: &StageCtx, pending: &mut Vec<Object>, height: &mut [i16], report: &mut Report) {
    let res = ctx.terrain.height_res;
    let watch = report.watch.clone();
    let cast_one = |collider: &Object| {
        let (min, max) = collider.bounds;
        cast_rays(ctx.terrain, raycast::Mode::DEFAULT, collider, res, min, max, &watch)
    };
    if !watch.is_empty() {
        for collider in pending.iter() {
            apply_hits(ctx.terrain, collider, res, &cast_one(collider), height, report);
        }
        pending.clear();
        return;
    }
    let mut casts: Vec<Option<Cast>> = (0..pending.len()).map(|_| None).collect();
    let jobs = &*pending;
    ctx.par.map1(&mut casts, 1, |start, slots| {
        for (k, slot) in slots.iter_mut().enumerate() {
            *slot = Some(cast_one(&jobs[start + k]));
        }
    });
    for (collider, cast) in pending.iter().zip(&casts) {
        apply_hits(ctx.terrain, collider, res, cast.as_ref().expect("every slot is cast"), height, report);
    }
    pending.clear();
}

/// Cells to narrate, from `spec` (`Debug::height_watch`, `Debug::water_watch`) as
/// `row,col;row,col;...` — row is `i` (z), col is `j`.
///
/// A layer diff names the cells that are wrong and nothing about why. This names, for one cell,
/// every object that reached it, whether the ray hit, what it proposed and whether it won the max —
/// which separates "the raycast is an ulp out" from "an object is missing", "an object should not be
/// here" and "the cell rectangle does not reach". Those need different fixes and the diff cannot
/// tell them apart.
pub(super) fn watched(spec: Option<&str>) -> Vec<(i32, i32)> {
    let Some(spec) = spec else { return Vec::new() };
    spec.split(';')
        .filter_map(|pair| {
            let (row, col) = pair.trim().split_once(',')?;
            Some((row.trim().parse().ok()?, col.trim().parse().ok()?))
        })
        .collect()
}

/// How far the composed pose is from the composed matrix. See [`Report::pose_error`].
fn pose_error(collider: &Object, rows: &[[f32; 4]; 4]) -> f32 {
    let rebuilt = Matrix4x4::trs(collider.position, collider.rotation, collider.scale).m;
    let mut worst = 0.0f32;
    for r in 0..4 {
        for c in 0..4 {
            worst = worst.max((rebuilt[r][c] - rows[r][c]).abs());
        }
    }
    worst
}
