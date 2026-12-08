//! Loading one `PlaceMonuments` instance from its scene fields, so it can be *run* rather than
//! replayed.
//!
//! `worldgen-lab replay` is a scoring harness: it needs a recorded draw stream, a recorded score stream, and a snapshot boundary to
//! load them against. A chained run has none of those. It has the world in memory, the stage's
//! fields, and the prefab metadata — and it needs the placements, not a comparison.
//!
//! What is shared is everything between the fields and the attempt loop: resolving `ResourceFolder`
//! to prefabs, expanding the element array, shuffling and sorting it into load order, and reading
//! the rule arrays off each prefab. That lives here; the CLI keeps its printing and its stream
//! diffing.
//!
//! # The element count is required here and optional in the replay
//!
//! The replay's loader can solve the element count out of the RNG stream when a dump predates
//! it — `Shuffle` draws exactly twice per element, so the seed it leaves pins the total. There is no
//! stream here, so a dump without counts is an error rather than a guess. A wrong element count
//! does not merely misplace a monument: it changes the shuffle, and every draw after it.

use crate::formats::json::Value;
use crate::prefab::monument::MonumentPrefab;
use crate::prefab::order;
use crate::stagekit::monument::{boatpath, curve, placement, replay, score};
use crate::{prefab::decor_component, prefab::terrain_checks, unity::gjk, prefab::spawnfilter, prefab::terrainanchor, unity};

/// One `PlaceMonuments` instance, loaded and ready for [`place`].
pub(crate) struct Loaded {
    /// The folder members, before the shuffle — `arranged` indexes into this.
    pub(crate) loaded: Vec<MonumentPrefab>,
    /// The element array in load order: one entry per *slot*, so a folder listing a prefab three
    /// times appears three times.
    pub(crate) arranged: Vec<usize>,
    pub(crate) instance: placement::Instance,
    pub(crate) prefabs: Vec<placement::Prefab>,
    pub(crate) decor: Vec<Vec<decor_component::DecorComponent>>,
    pub(crate) filter: spawnfilter::SpawnFilter,
    /// The stage seed **after** `Shuffle` has consumed its draws, which is where the attempt loop
    /// starts.
    pub(crate) seed: u32,
}

/// `ResourceFolder`, split. One instance declares four folders in one string — Main Monuments is
/// `"monument/xlarge,monument/large,monument/medium,monument/small"` — and the game loads and
/// shuffles each separately before sorting the concatenation once.
pub(crate) fn folders(fields: &Value) -> Vec<&str> {
    fields
        .get("ResourceFolder")
        .and_then(Value::string)
        .unwrap_or("")
        .split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .collect()
}

/// `Process`' early returns, taken before any `Prefab.Load` and so before any draw:
/// `NexusOnly && !World.Nexus` (no nexus world is generated here), then
/// `if (World.Size < MinWorldSize) return;` — the **instance** field, not `MonumentInfo.MinWorldSize`
/// (Mountains: 5000 on the instance, 0 on `mountain_1`). `PlaceMonumentsRoadside` has the second only
/// and no `NexusOnly` field, so it reads the same.
pub(crate) fn returns_early(fields: &Value, size: u32) -> bool {
    let nexus_only = fields.get("NexusOnly").and_then(Value::bool) == Some(true);
    let min = fields.get("MinWorldSize").and_then(Value::i64).unwrap_or(0);
    nexus_only || (size as i64) < min
}

/// `fields` is the stage record's **inner** `fields` object, as `StageCtx` carries it — not the
/// whole record. `seed` is the record's `seedIn`, which `WorldSetup` derives per stage index and no
/// stage inherits from its predecessor.
///
/// `by_folder` is one list per name in `ResourceFolder`, each in **file order** — which is
/// `Prefab.Load` order, and so the order `ArrayEx.Shuffle` permutes and `BubbleSort` stabilises
/// against. [`crate::stagekit::monument::rules::read_folder`] produces exactly that; do not sort it.
pub(crate) fn load(
    fields: &Value,
    seed: u32,
    size: u32,
    by_folder: Vec<Vec<MonumentPrefab>>,
) -> Result<Loaded, String> {
    let names = folders(fields);
    if by_folder.len() != names.len() {
        return Err(format!("{} folders declared but {} supplied", names.len(), by_folder.len()));
    }
    let mut loaded: Vec<MonumentPrefab> = Vec::new();
    let mut per_folder: Vec<Vec<usize>> = Vec::new();
    // A folder may be empty: a `WorldConfig` switch skipped it or the prefab filter removed every
    // member. A folder with no records at all is already an error in `rules::read_folder`.
    for prefabs in by_folder {
        let start = loaded.len();
        loaded.extend(prefabs);
        per_folder.push((start..loaded.len()).collect());
    }
    // The flag exists for exactly this: `MonumentDump` writes `null` rule arrays outside the folder
    // it was scoped to, and running the selection against those means no decor components and no
    // anchors — every monument misplaced, nothing reported. See `dump::ATTRIBUTE_KEYS`.
    if loaded.iter().any(|p| !p.rules_captured) {
        return Err(format!(
            "no rule data for {:?} — re-capture with MAPX_MONUMENT_DUMP=1",
            names.join(",")
        ));
    }

    let mut expanded: Vec<Vec<usize>> = Vec::new();
    for indices in &per_folder {
        let mut slots = Vec::new();
        for i in indices {
            let count = loaded[*i].count.ok_or_else(|| {
                format!("{}: monuments.json predates the element count — re-capture", loaded[*i].name)
            })?;
            slots.extend(std::iter::repeat_n(*i, count));
        }
        expanded.push(slots);
    }
    let mut state = seed;
    let arranged = order::arrange(&mut expanded, &mut state, |i| loaded[*i].rank);

    let decor: Vec<Vec<decor_component::DecorComponent>> = arranged
        .iter()
        .map(|i| decor_component::read(&loaded[*i].rules["decorComponents"]))
        .collect::<Result<_, _>>()?;
    let anchors: Vec<Vec<terrainanchor::TerrainAnchor>> = arranged
        .iter()
        .map(|i| terrainanchor::read(&loaded[*i].rules["terrainAnchors"]))
        .collect::<Result<_, _>>()?;

    let borrowed: Vec<&MonumentPrefab> = loaded.iter().collect();
    Ok(Loaded {
        instance: instance(fields, size)?,
        prefabs: prefabs(&borrowed, &arranged, &anchors)?,
        filter: spawnfilter::read(fields.get("Filter"))?,
        loaded,
        arranged,
        decor,
        seed: state,
    })
}

/// Run the instance's whole search and return what it placed, with the slot each came from.
///
/// Unbounded: this is the game's `8 × 10 000` loop, not a recording's length. See
/// [`replay::Generator::unbounded`] for why that distinction matters.
pub(crate) fn place(
    loaded: &Loaded,
    terrain: &crate::terrain::Terrain,
    sampler: &crate::terrain::sample::Sampler,
    world_seed: u32,
    placed: &crate::stagekit::monument::distanceinfo::Placed,
    world: placement::World,
    exec: placement::Exec,
) -> placement::Outcome {
    let elements: Vec<replay::Element> = loaded
        .arranged
        .iter()
        .zip(&loaded.decor)
        .map(|(i, decor)| {
            let scale = loaded.loaded[*i].local_scale;
            replay::Element { decor, scale: unity::v3(scale[0], scale[1], scale[2]) }
        })
        .collect();
    let stage = replay::Stage {
        seed: loaded.seed,
        world_seed,
        filter: loaded.filter,
        elements: &elements,
    };
    let generator = replay::Generator::unbounded(&stage, terrain, sampler, exec.par);
    placement::run(
        &loaded.instance,
        &loaded.prefabs,
        placed,
        sampler,
        &stage.filter,
        world,
        terrain.size as f32,
        // No recorded stream here to diff a score against — see `placement::Outcome::record_scores`.
        false,
        exec,
        generator,
    )
}

/// What the stage hands `World.AddPrefab`, in the order `Process`' final `foreach` walks `b`.
///
/// The rotation is the **raw** one the search settled on, not the euler round trip — `Added::new`
/// applies the conversion that `Serialization.AddPrefab` records. See [`crate::formats::addprefab`].
pub(crate) fn added(loaded: &Loaded, outcome: &placement::Outcome) -> Vec<crate::formats::addprefab::Added> {
    outcome
        .placed
        .iter()
        .zip(&outcome.slots)
        .map(|(spawn, slot)| {
            let prefab = &loaded.loaded[loaded.arranged[*slot]];
            crate::formats::addprefab::Added::new(
                "Monument",
                prefab.id,
                spawn.position,
                spawn.rotation,
                spawn.scale,
            )
        })
        .collect()
}

/// The scene-serialised instance fields. Public because `worldgen-lab replay` builds the same
/// `placement::Instance` from the same fields — one spelling of `MinDistanceSameType` and the
/// step-curve check, not two that can drift apart.
pub fn instance(fields: &Value, size: u32) -> Result<placement::Instance, String> {
    let mode = |name: &str, fallback: score::DistanceMode| {
        match fields.get(name).and_then(Value::string) {
            Some("Min") => score::DistanceMode::Min,
            Some("Max") => score::DistanceMode::Max,
            Some("Any") => score::DistanceMode::Any,
            _ => fallback,
        }
    };
    let int = |name: &str, fallback: i32| {
        fields.get(name).and_then(Value::i64).unwrap_or(fallback as i64) as i32
    };
    let keys = curve::read(fields.path("TargetCountWorldSizeMultiplier.$curve"));
    // Not a warning: the multiplier caps how many monuments the stage may place, so a wrong one
    // truncates the stage rather than nudging a position. Every curve in the corpus is a step
    // function — 1.0 at or above the threshold, else 0.5. See `crate::stagekit::monument::curve`.
    if !keys.is_empty() && !curve::is_step(&keys) {
        return Err("TargetCountWorldSizeMultiplier is not a step curve — AnimationCurve.Evaluate needs a real Hermite evaluator".into());
    }
    Ok(placement::Instance {
        settings: score::Settings {
            min_distance_same_type: int("MinDistanceSameType", 500),
            min_distance_different_type: int("MinDistanceDifferentType", 0),
            distance_same_type: mode("DistanceSameType", score::DistanceMode::Max),
            distance_different_type: mode("DistanceDifferentType", score::DistanceMode::Any),
        },
        // Read, not assumed: 10000/8/8 on every instance dumped so far, but they are fields, and
        // `individual_candidates` controls the break that ends the draw stream — an instance that
        // differs would produce a wrong stream with no other symptom.
        attempts: int("Attempts", 10_000).max(0) as usize,
        individual_candidates: int("IndividualCandidates", 8),
        target_count: int("TargetCount", 0),
        target_count_multiplier: if keys.is_empty() { 1.0 } else { curve::evaluate(&keys, size as f32) },
    })
}

/// The scored prefab array, in load order. Public for the same reason as [`instance`]: this is
/// where a prefab's bounds, priority, gates and Boat connects are read off the dump, and the replay
/// harness needs the identical reading or its score stream tests a different port.
pub fn prefabs(
    loaded: &[&MonumentPrefab],
    arranged: &[usize],
    anchors: &[Vec<terrainanchor::TerrainAnchor>],
) -> Result<Vec<placement::Prefab>, String> {
    arranged
        .iter()
        .zip(anchors)
        .map(|(index, anchors)| {
            let prefab = loaded[*index];
            Ok(placement::Prefab {
                folder: prefab.folder.clone(),
                bounds: gjk::Bounds::from_size(
                    unity::v3(prefab.bounds_center[0], prefab.bounds_center[1], prefab.bounds_center[2]),
                    unity::v3(prefab.bounds_size[0], prefab.bounds_size[1], prefab.bounds_size[2]),
                ),
                tier: prefab.tier,
                priority: prefab.priority,
                min_world_size: prefab.min_world_size as f32,
                lake: prefab
                    .lake_min_water_level
                    .map(|min_water_level| crate::stagekit::monument::checkplacement::LakeWaterBody { min_water_level }),
                anchors: anchors.clone(),
                dungeon_entrance: match (prefab.has_dungeon_entrance, prefab.dungeon_entrance) {
                    (true, None) => {
                        return Err(format!(
                            "{}: has a DungeonEntrance but the trace predates the probe resolving it — re-capture",
                            prefab.name
                        ))
                    }
                    (_, resolved) => resolved,
                },
                environment_volumes: crate::prefab::envvolume::read_volumes(&prefab.rules["environmentVolumes"])?,
                terrain_filters: terrain_checks::read_filters(&prefab.rules["terrainFilters"])?,
                terrain_checks: terrain_checks::read_checks(&prefab.rules["terrainChecks"]),
                has_unported_rules: !prefab.rules["waterChecks"].is_empty(),
                environment_volume_checks: crate::prefab::envvolume::read_checks(&prefab.rules["environmentVolumeChecks"])?,
                boat_connects: boatpath::read_connects(&prefab.rules["pathConnects"])
                    .map_err(|m| format!("{}: {m}", prefab.name))?,
                // Needs the placement bake, which this reader does not open — see
                // `stages::monument_terrain::height_blend::attach`.
                height_blend: None,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests;
