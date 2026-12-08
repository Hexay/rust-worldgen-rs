//! `AddToWaterMap.Process` — the water and topology half of `ProcessProceduralObjects`.
//!
//! <!-- spec: Assembly-CSharp/AddToWaterMap#Process -->
//! ```csharp
//! WaterBody component = GetComponent<WaterBody>();
//! Collider component2 = GetComponent<Collider>();
//! Bounds bounds = component2.bounds;
//! int mask = ((component != null) ? component.GetTopologyMask() : 0);
//! float num = TerrainMeta.NormalizeY(bounds.max.y);
//! int num2 = TerrainMeta.WaterMap.Index(TerrainMeta.NormalizeX(bounds.min.x));
//! int num3 = TerrainMeta.WaterMap.Index(TerrainMeta.NormalizeZ(bounds.max.x));
//! int num4 = TerrainMeta.WaterMap.Index(TerrainMeta.NormalizeX(bounds.min.z));
//! int num5 = TerrainMeta.WaterMap.Index(TerrainMeta.NormalizeZ(bounds.max.z));
//! bool flag = component2 is BoxCollider && base.transform.rotation == Quaternion.identity;
//! for (int i = num4; i <= num5; i++) {
//!     float normZ = TerrainMeta.WaterMap.Coordinate(i);
//!     for (int j = num2; j <= num3; j++) {
//!         float normX = TerrainMeta.WaterMap.Coordinate(j);
//!         Vector3 origin = new Vector3(TerrainMeta.DenormalizeX(normX), bounds.max.y + 1f,
//!                                      TerrainMeta.DenormalizeZ(normZ));
//!         if (!flag) {
//!             Ray ray = new Ray(origin, Vector3.down);
//!             if (!component2.Raycast(ray, out var hitInfo, bounds.size.y + 1f + 1f)) continue;
//!             num = TerrainMeta.NormalizeY(hitInfo.point.y);
//!         }
//!         float height = TerrainMeta.HeightMap.GetHeight01(normX, normZ);
//!         if (num < height - TerrainMeta.OneOverSize.z) continue;
//!         if (component != null) {
//!             if (automaticallyAddTerrainTopology) TerrainMeta.TopologyMap.AddTopology(normX, normZ, mask);
//!             if (component.Type == WaterBodyType.Lake
//!                 && !TerrainMeta.TopologyMap.GetTopology(normX, normZ, 196608)) continue;
//!         }
//!         if (!(TerrainMeta.WaterMap.GetHeight01(j, i) >= num)) TerrainMeta.WaterMap.SetHeight(j, i, num);
//!     }
//! }
//! ```
//!
//! Two families run it: the chunks `GenerateRiverMeshes` builds (`ctx.procedural`, `Kind::Water`) and
//! the `AddToWaterMap`s baked prefabs carry — lakes, swamps, oases, monument pools — placed exactly as
//! the height half places its objects ([`super::spawned`]).
//!
//! # Things here that are not the height half's spellings
//!
//! **The loop bounds mix their axes.** `num3` is `NormalizeZ(bounds.max.x)` and `num4` is
//! `NormalizeX(bounds.min.z)`. Harmless only because a Rust map is square; transcribed literally.
//!
//! **The ray starts a metre above the box and travels two metres further** — `bounds.max.y + 1f`
//! over `bounds.size.y + 1f + 1f`.
//!
//! **`num` survives a miss.** It is assigned before the loop and only reassigned on a hit, so for a
//! box collider at identity rotation — where the raycast is skipped — every cell uses the box's top.
//!
//! **The ground test samples bilinearly** — `GetHeight01(normX, normZ)`, the float overload — and its
//! subtraction is an unstored Mono temporary, so it is evaluated wide.
//!
//! **The write is a `>=` guard, not a `>` max**, negated so that a NaN compares false and writes.
//!
//! **`Quaternion ==` is a dot test**, `Dot(a, b) > 1 - 1e-6`, not a bitwise one.
//!
//! # Oracle
//!
//! `probe/ProceduralWaterTrace.cs` (`probe-run -ProcObj`) captures every object's mesh, pose,
//! origins and hits. Every object was bit-exact against the build-288 capture, including the convex
//! `MeshCollider`s (lake and toxic cylinders), which raycast a cooked hull's planes — see
//! `physx::convex`. Its tests were retired with that capture; recover them from git history.

use crate::formats::bake::height_maps::{Library, WaterObject};
use crate::unity::physx::{self, Object};
use crate::unity::quat::Quat;
use crate::terrain::sample::{self, coordinate, normalize_y};
use crate::stagekit::StageCtx;
use crate::unity::v3;

use super::spawned::{collider_bounds, place, set_bounds, Spawn};
use super::trigrid::TriGrid;

mod cast;
use cast::{cast_cells, Rays};

#[derive(Default)]
pub(crate) struct Report {
    pub(crate) objects: usize,
    /// Of those, the ones a baked prefab carried rather than a mesh stage built.
    pub(crate) prefab_objects: usize,
    pub(crate) cells: u64,
    pub(crate) raised: u64,
    /// Topology cells that gained a bit.
    pub(crate) topology: u64,
}

/// What `Process` reads off the component and its `WaterBody`, beyond the collider.
struct Body {
    /// `WaterBodyType`, `None` with no `WaterBody` — then no topology and no Lake gate.
    kind: Option<i32>,
    auto_topology: bool,
    /// `component2 is BoxCollider` — the only collider whose raycast can be skipped.
    is_box: bool,
}

const LAKE: i32 = 4;
/// The `GetTopology` mask the Lake gate tests.
const LAKE_GATE: i32 = 196608;

/// `WaterBody.GetTopologyMask`.
fn topology_mask(kind: i32) -> i32 {
    match kind {
        1 | 16 => 128,  // Ocean, Moonpool
        2 => 16384,     // River
        _ => 65536,     // Lake, Pool, Radioactive and anything else
    }
}

/// The water and topology layers, written one `AddToWaterMap` at a time against the height layer as
/// it stands — the caller decides the order; see [`super::registration`].
pub(crate) struct Run {
    pub(crate) water: Vec<i16>,
    pub(crate) topology: Vec<i32>,
    pub(crate) report: Report,
    dump: super::replay::Dump,
}

impl Run {
    /// `None` when the boundary carries no water layer to write.
    pub(crate) fn new(ctx: &StageCtx) -> Option<Run> {
        Some(Run {
            water: ctx.input.water.clone()?,
            topology: ctx.input.topology.clone(),
            report: Report::default(),
            dump: super::replay::Dump::named(ctx.debug.procobj_dump.clone(), "procobj-water-objects.bin"),
        })
    }

    /// A `GenerateRiverMeshes` chunk.
    pub(crate) fn river(&mut self, ctx: &StageCtx, placed: &physx::Placed, height: &[i16]) {
        // A bare `AddComponent<AddToWaterMap>()` beside a River `WaterBody`, so
        // `automaticallyAddTerrainTopology` is its default `false`.
        let river = Body { kind: Some(2), auto_topology: false, is_box: false };
        let Some((lo, hi)) = placed.local_box() else { return };
        let mut collider = Object {
            index: -1,
            name: placed.name.to_string(),
            collider: physx::Collider::Mesh,
            position: placed.position,
            // A chunk's GameObject carries only `transform.position`; see `physx::Placed`.
            rotation: Quat { x: 0.0, y: 0.0, z: 0.0, w: 1.0 },
            scale: v3(1.0, 1.0, 1.0),
            exact_scale: None,
            local_to_world: placed.local_to_world(),
            world_to_local: placed.world_to_local(),
            bounds: (lo, hi),
            bounds_size: Default::default(),
            vertices: placed.vertices.clone(),
            indices: placed.indices.clone(),
        };
        let Some(bounds) = collider_bounds(&collider) else { return };
        set_bounds(&mut collider, bounds);
        self.dump.push(&collider, lo, hi, None, &[]);
        process(ctx, &collider, None, &river, &mut self.water, &mut self.topology, height, &mut self.report);
    }

    /// One baked prefab's water object under its spawn.
    pub(crate) fn prefab(&mut self, ctx: &StageCtx, library: &Library, spawn: &Spawn, object: &WaterObject, height: &[i16]) {
        let Some(placed) = place(library, spawn, &object.object) else { return };
        let is_box = matches!(object.object.collider, crate::formats::bake::height_maps::Collider::Box { .. });
        let body = Body { kind: object.body, auto_topology: object.auto_topology, is_box };
        self.report.prefab_objects += 1;
        self.dump.push(&placed.collider, placed.lo, placed.hi, Some(spawn.root), &placed.levels);
        let (water, topology) = (&mut self.water, &mut self.topology);
        process(ctx, &placed.collider, placed.hull.as_ref(), &body, water, topology, height, &mut self.report);
    }

    pub(crate) fn finish(self) -> (Vec<i16>, Vec<i32>, Report) {
        self.dump.finish();
        (self.water, self.topology, self.report)
    }
}

/// One object's `Process`. `collider.bounds` is `Collider.bounds`; `hull` is set for a convex one.
#[allow(clippy::too_many_arguments)]
fn process(
    ctx: &StageCtx,
    collider: &Object,
    hull: Option<&crate::unity::physx::convex::Hull>,
    body: &Body,
    water: &mut [i16],
    topology: &mut [i32],
    height: &[i16],
    report: &mut Report,
) {
    let res = ctx.terrain.height_res;
    let topology_res = (topology.len() as f64).sqrt() as i32;
    let (min, max) = collider.bounds;
    report.objects += 1;

    // Mixed axes, exactly as the C# has them — see this module's header.
    let x0 = sample::index(sample::normalize_x(ctx.terrain, min.x), res);
    let x1 = sample::index(sample::normalize_z(ctx.terrain, max.x), res);
    let z0 = sample::index(sample::normalize_x(ctx.terrain, min.z), res);
    let z1 = sample::index(sample::normalize_z(ctx.terrain, max.z), res);
    let distance = collider.bounds_size.y + 1.0 + 1.0;
    // `Quaternion.operator ==` against the identity: the dot is `w`.
    let skip_raycast = body.is_box && collider.rotation.w > 1.0 - 1e-6;
    let one_over_size_z = 1.0f32 / ctx.terrain.extent.z;

    let watch = super::height::watched(ctx.debug.water_watch.as_deref());
    // The height half's grid over this half's own (mixed-axis) rectangle: a cell with no triangle
    // under it cannot hit, and the rest see their triangles in ascending order. Mesh rays only — a
    // hull casts planes, not triangles.
    let grid = (hull.is_none() && !skip_raycast).then(|| TriGrid::build(collider, ctx.terrain, res, (x0, x1), (z0, z1)));
    let rays = Rays { x: (x0, x1), z: (z0, z1), top: max.y + 1.0, distance };
    let hits = (!skip_raycast).then(|| cast_cells(ctx, collider, hull, grid.as_ref(), &rays, &watch));
    // Assigned once, outside the loop, and only overwritten on a hit — which is what keeps this
    // loop serial.
    let mut level = normalize_y(ctx.terrain, max.y);
    for i in z0..=z1 {
        let norm_z = coordinate(i, res);
        for j in x0..=x1 {
            let norm_x = coordinate(j, res);
            report.cells += 1;
            if let Some(hits) = &hits {
                let hit = hits[rays.slot(i, j)];
                if watch.contains(&(i, j)) {
                    let origin = rays.origin(ctx.terrain, res, i, j);
                    let level = hit.map(|y| normalize_y(ctx.terrain, y));
                    crate::say!(
                        "  WATER_WATCH {i},{j} {} origin {origin:?} hit {hit:?} level {level:?} short {:?} water {}",
                        collider.name,
                        level.map(|l| l as f64 * 32767.0),
                        water[(i * res + j) as usize]
                    );
                }
                let Some(hit_y) = hit else { continue };
                level = normalize_y(ctx.terrain, hit_y);
            }

            let ground = sample::height01_norm(height, res, norm_x, norm_z);
            if (level as f64) < ground as f64 - one_over_size_z as f64 {
                continue;
            }
            if let Some(kind) = body.kind {
                let at = (sample::index(norm_z, topology_res) * topology_res + sample::index(norm_x, topology_res)) as usize;
                if body.auto_topology {
                    let before = topology[at];
                    topology[at] |= topology_mask(kind);
                    report.topology += (topology[at] != before) as u64;
                }
                if kind == LAKE && topology[at] & LAKE_GATE == 0 {
                    continue;
                }
            }
            let at = (i * res + j) as usize;
            // Negated `>=`, not `<` — see the header.
            if !(crate::math::mathx::short2float(water[at]) >= level) {
                // `TerrainWaterMap.SetHeight` is a Mono call site too — see `mathx::float2short_mono`.
                water[at] = crate::math::mathx::float2short_mono(level);
                report.raised += 1;
            }
        }
    }
}
