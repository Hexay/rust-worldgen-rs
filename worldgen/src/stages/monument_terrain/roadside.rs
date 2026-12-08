//! `PlaceMonumentsRoadside`'s selection, wired to a `StageCtx`.
//!
//! The loop itself is [`crate::stagekit::monument::roadside::place`] and the candidate geometry is
//! [`crate::stagekit::monument::roadside::candidates`]. This is the wiring: the folder load, the road
//! connectors each prefab reduces to, the eligible roads, and the `Straighten` the winners owe the
//! splines afterwards.
//!
//! # The connectors come from the bake, not from the capture
//!
//! `Process` reads `terrainPathConnect.transform.position` off every `TerrainPathConnect` of type
//! `Road` in the prefab. During `PreProcess` the prefab sits at the origin, so that world position is
//! the position relative to the prefab root — which is exactly what `tools/prefabbake
//! --write-connects` composes into [`crate::stagekit::dungeon::bake::Connect::local`]. `InfrastructureType.Road`
//! is 0.
//!
//! # What is refused rather than guessed
//!
//! A non-empty `Monuments` array, the `GameObjectRef[]` path beside `ResourceFolder`. It shuffles
//! and appends into the same list, so ignoring it would shift every later draw. It is empty in every
//! corpus instance, which is why it is a stop and not a branch: an untested branch that silently
//! runs is worse than one that says it is untested.
//!
//! A `tunnel-entrance` folder is skipped while `World.Config.BelowGroundRails` is off, as `Process`
//! does; no corpus instance of this stage names one.

use crate::formats::json::Value;
use crate::stagekit::monument::roadside::{self, Group, RoadMode};
use crate::stagekit::StageCtx;
use crate::unity::Vec3;

const RIVER: i32 = 16384;

/// What the stage claims, plus the roads it rewrote.
pub(crate) struct Selected {
    pub(crate) added: Vec<crate::formats::addprefab::Added>,
    /// Every `Road` path with the winners' spans straightened, or `None` when nothing was placed.
    ///
    /// `None` and "an untouched copy" are not the same claim: `StageOut::paths` is scored per index
    /// against the `-out` snapshot, so claiming roads this stage did not change is still a claim.
    pub(crate) roads: Option<Vec<crate::stagekit::path::PathList>>,
}

pub(crate) fn run(ctx: &StageCtx) -> Result<Selected, String> {
    if crate::stagekit::monument::stage::returns_early(ctx.fields, ctx.terrain.size) {
        return Ok(Selected { added: Vec::new(), roads: None });
    }
    let folders = crate::stagekit::monument::stage::folders(ctx.fields);
    if !ctx.fields.get("Monuments").map(Value::array).unwrap_or_default().is_empty() {
        return Err("the Monuments GameObjectRef[] path is not ported — it shuffles into the same \
                    list as the folder load, so every later draw depends on it"
            .to_string());
    }

    let config = &ctx.inputs.config;
    let by_folder: Vec<Vec<crate::prefab::monument::MonumentPrefab>> = folders
        .iter()
        .map(|folder| {
            // `Process` skips the folder outright, before `Prefab.Load`.
            if folder.contains("tunnel-entrance") && !config.below_ground_rails {
                return Ok(Vec::new());
            }
            let records = crate::stagekit::monument::rules::read_allowed(ctx.trace, ctx.inputs, folder)?;
            records.iter().map(crate::prefab::monument::one).collect::<Result<Vec<_>, String>>()
        })
        .collect::<Result<_, String>>()?;
    let mut loaded = crate::stagekit::monument::stage::load(ctx.fields, ctx.seed, ctx.terrain.size, by_folder)?;
    // `PlaceMonumentsRoadside` hard-codes River rather than reading a field.
    super::height_blend::attach(ctx, &mut loaded, RIVER)?;

    let mode = RoadMode::from_field(ctx.fields.get("RoadType"))?;
    let roads = ctx.paths_of("Road")?;
    let library = crate::stagekit::dungeon::bake::open(&ctx.inputs.bakes)?;

    // One group per SLOT. `Prefab.Load` builds a fresh `Prefab<T>` per name entry and `Prefab`
    // has no `operator ==`, so `prefab == prefab2` never fires and each duplicate slot gets its own
    // group and its own candidate list (confirmed by probe/RoadsideTrace.cs).
    let mut groups: Vec<Group> = Vec::new();
    let mut group_of: Vec<usize> = Vec::new();
    for (slot, &member) in loaded.arranged.iter().enumerate() {
        let record = &loaded.loaded[member];
        let scale = record.local_scale;
        let mut candidates = Vec::new();
        // `World.Size < component.MinWorldSize` skips the whole candidate walk, leaving the group
        // present but empty — so the shuffle still sees it and the stream is unchanged.
        if (ctx.terrain.size as f32) >= loaded.prefabs[slot].min_world_size {
            let connectors = roadside::connectors(&road_connects(&library, &record.name));
            for (index, road) in roads.iter().enumerate() {
                if mode.accepts(road.hierarchy) {
                    roadside::candidates(index, &road.path, connectors, &mut candidates);
                }
            }
        }
        // Refused, not defaulted. `false` would move every monument carrying a link out of the
        // candidate's same-type set and into the different-type one, swapping a 500 m spacing for a
        // 50 m one — which reads as a stage that placed more, not as a missing field.
        let has_dungeon_link = record.has_dungeon_link.ok_or_else(|| {
            format!(
                "{} has no monumentInfo.HasDungeonLink in the dump, and \
                 PlaceMonumentsRoadside.GetDistanceInfo partitions on it — re-capture the rules",
                record.name
            )
        })?;
        group_of.push(groups.len());
        groups.push(Group {
            prefab: &loaded.prefabs[slot],
            slot,
            scale: Vec3 { x: scale[0], y: scale[1], z: scale[2] },
            has_dungeon_link,
            candidates,
        });
    }

    // `MAPX_ROADSIDE_PROBE=x,z;x,z` — the nearest candidate this run generated to each named point.
    // Splits the two halves of a wrong answer: if the game's own placements are in the candidate set
    // then the geometry is right and the loop or the stream is wrong, and if they are not it is the
    // other way round. Diagnostic only; it decides nothing.
    if let Some(probe) = ctx.debug.roadside_probe.as_deref() {
        for point in probe.split(';').filter(|s| !s.is_empty()) {
            let mut parts = point.split(',').filter_map(|n| n.trim().parse::<f32>().ok());
            let (Some(x), Some(z)) = (parts.next(), parts.next()) else { continue };
            let mut nearest = f32::MAX;
            for group in &groups {
                for candidate in &group.candidates {
                    let (dx, dz) = (candidate.position.x - x, candidate.position.z - z);
                    nearest = nearest.min((dx * dx + dz * dz).sqrt());
                }
            }
            crate::say!("  probe ({x:.1}, {z:.1}) nearest candidate {nearest:.3} m");
        }
        let total: usize = groups.iter().map(|g| g.candidates.len()).sum();
        crate::say!("  probe: {} groups, {total} candidates", groups.len());
        for group in &groups {
            let per_road: Vec<usize> = (0..roads.len())
                .map(|r| group.candidates.iter().filter(|c| c.road == r).count())
                .collect();
            crate::say!("  probe: slot {} {} candidates, per road {per_road:?}", group.slot, group.candidates.len());
        }
        for (index, road) in roads.iter().enumerate() {
            crate::say!(
                "  probe: road {index} hierarchy {} points {} length {:.3} offsets {:.3}/{:.3}",
                road.hierarchy,
                road.path.points.len(),
                road.path.length,
                road.path.start_offset(),
                road.path.end_offset()
            );
        }
    }

    // `TerrainMeta.Path.Monuments` as this stage found it. The boundary's when there is one — that
    // is cross-stage state and the capture is its answer — and this run's own spawns otherwise.
    // Without this the selection cannot be replayed at all: `ctx.spawns` is empty under `stage`.
    let landmarks = ctx.input_dir.join("landmarks.json");
    let mut placed = if landmarks.exists() {
        crate::stagekit::monument::landmarks::read(&landmarks)?
    } else {
        super::select::derived_placed(ctx)?
    };
    placed.links = links(ctx, &placed)?;
    let scene = super::select::resolved_scene(ctx)?;
    let boat = crate::stagekit::monument::boatpath::BoatPath::new(ctx.input.water.as_deref());
    let world = crate::stagekit::monument::placement::World { env_volumes: scene.as_ref(), boat: Some(&boat) };
    let sampler = ctx.input.sampler(crate::unity::slerp::Model::default(), true);

    let mut seed = loaded.seed;
    let outcome = ctx.profile.time("roadside search", || {
        roadside::place(
            &groups,
            &group_of,
            // `group_of` is `array7`: one entry per slot, sharing a group where a folder repeats.
            &loaded.instance,
            &placed,
            &sampler,
            &loaded.filter,
            world,
            ctx.terrain.size as f32,
            &mut seed,
            ctx.debug,
            ctx.par,
            ctx.profile,
        )
    });

    let added: Vec<crate::formats::addprefab::Added> = outcome
        .placed
        .iter()
        .zip(&outcome.slots)
        .map(|(spawn, slot)| {
            let record = &loaded.loaded[loaded.arranged[*slot]];
            crate::formats::addprefab::Added::new(
                "Monument",
                record.id,
                spawn.position,
                spawn.rotation,
                spawn.scale,
            )
        })
        .collect();
    for record in &added {
        crate::say!(
            "  AddPrefab Monument {} at ({:.3}, {:.3}, {:.3})",
            record.id, record.position.x, record.position.y, record.position.z
        );
    }
    if added.is_empty() {
        crate::say!("  AddPrefab: this instance places nothing");
        return Ok(Selected { added, roads: None });
    }

    // `Straighten` on each winner, then `RecalculateLength` once per touched path — the C# collects
    // the paths into a `HashSet` first, so a road straightened twice is recomputed once.
    let mut roads = roads;
    let mut touched: Vec<usize> = Vec::new();
    for &(road, start, end) in &outcome.straightened {
        let Some(path) = roads.get_mut(road) else { continue };
        roadside::straighten(&mut path.path, start, end, crate::unity::slerp::Model::default());
        if !touched.contains(&road) {
            touched.push(road);
        }
    }
    for road in touched {
        roads[road].path.recalculate_length();
    }
    Ok(Selected { added, roads: Some(roads) })
}

/// `HasDungeonLink`/`WantsDungeonLink` for each placed monument, in `placed.monuments` order.
///
/// Refuses on a name it cannot resolve rather than defaulting the pair to `false`. Defaulting is not
/// neutral here: `(false, false)` puts a monument in the different-type set, which is gated at
/// `MinDistanceDifferentType` (50 m at order 73) instead of `MinDistanceSameType` (500 m) — so a
/// missing flag shows up as extra monuments packed too closely, which looks like a placement bug
/// rather than a missing input.
fn links(
    ctx: &StageCtx,
    placed: &crate::stagekit::monument::distanceinfo::Placed,
) -> Result<Vec<crate::stagekit::monument::distanceinfo::Link>, String> {
    if placed.names.len() != placed.monuments.len() {
        return Err(format!(
            "{} placed monuments carry a name and {} do not — the link flags cannot be aligned",
            placed.names.len(),
            placed.monuments.len()
        ));
    }
    if placed.monuments.is_empty() {
        return Ok(Vec::new());
    }
    let mut names: Vec<String> = placed.names.clone();
    names.sort();
    names.dedup();
    let records = crate::stagekit::monument::rules::read(ctx.trace, ctx.inputs, &names)?;
    placed
        .names
        .iter()
        .map(|name| {
            let record = records.get(name).ok_or_else(|| {
                format!("{name} is placed but carries no record in the monument rules")
            })?;
            // Refused rather than defaulted: a scene-swept record from a probe older than the
            // `monumentInfo` sweep carries neither flag.
            let flag = |field: &str| match record.path(&format!("monumentInfo.{field}")) {
                Some(Value::Bool(flag)) => Ok(*flag),
                _ => Err(format!("{name}'s monument record carries no monumentInfo.{field}")),
            };
            Ok(crate::stagekit::monument::distanceinfo::Link {
                has: flag("HasDungeonLink")?,
                wants: flag("WantsDungeonLink")?,
            })
        })
        .collect()
}

/// The prefab's `Road` connectors, in the bake's child order, as positions relative to its root.
fn road_connects(library: &crate::stagekit::dungeon::bake::Library, prefab: &str) -> Vec<Vec3> {
    library
        .connects(prefab)
        .iter()
        .filter(|connect| connect.type_value == ROAD)
        .map(|connect| crate::unity::matrix::decompose(&connect.local).0)
        .collect()
}

/// `InfrastructureType.Road`, which is the first member and so 0.
const ROAD: i32 = 0;
