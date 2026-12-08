//! The stage entry point: resolve the dumps, assemble, score, then spawn.

use std::path::{Path, PathBuf};

use crate::unity::quat::Quat;
use crate::unity::slerp;
use crate::prefab::terrainmodifier;
use crate::unity::Vec3;

use crate::stagekit::{StageCtx, StageOut};
use super::{assemble, base_dump, score, Origin, World, ONE};

pub(crate) fn run(ctx: &StageCtx) -> Result<StageOut, String> {
    let connection_type = ctx.fields.get("ConnectionType").and_then(crate::formats::json::Value::string);
    if connection_type.unwrap_or("UnderwaterLab") == "UnderwaterLab" && !ctx.inputs.config.underwater_labs {
        return Ok(crate::stagekit::unchanged(ctx));
    }
    // `dungeon.json` is resolved first because it is the world-keyed one, and the rules dump is then
    // taken from beside it where possible — see [`link_rules_path`].
    // Absence, not failure — the same key the rest of the trace-free path uses. `dungeonrules.json`
    // is asset state and resolves from any capture, so only the run record is missing.
    let located = crate::prefab::dungeon::run::locate(ctx.trace, "GenerateDungeonBase");
    let rules_path = match &located {
        Ok(run_path) => link_rules_path(ctx.trace, run_path)?,
        Err(_) => crate::formats::runstate::asset_dump_where(ctx.trace, "dungeonrules.json", |path| {
            crate::formats::runstate::answers_with(path, "\"maxCountIdentifier\"")
        })
        .map_err(blocked)?
        .join("dungeonrules.json"),
    };
    // Only true when both files came from one run; a derived record has no dumped link ids to
    // compare against at all, which `score::report` is told by the same flag.
    let links_comparable = located.as_ref().map(|p| rules_path.parent() == p.parent()).unwrap_or(false);

    let rules = base_dump::read_rules(&rules_path)?;
    let derived;
    let record = match &located {
        Ok(run_path) => {
            let runs = base_dump::read_run(run_path)?;
            let at = runs
                .iter()
                .position(|r| r.connection_type == "UnderwaterLab")
                .or(if runs.is_empty() { None } else { Some(0) })
                .ok_or_else(|| {
                    blocked("dungeon.json holds no GenerateDungeonBase record".to_string())
                })?;
            for note in check_entrances(ctx, run_path, &runs[at].entrances)? {
                crate::say!("  {note}");
            }
            derived = runs;
            &derived[at]
        }
        Err(absent) => {
            derived = vec![crate::stages::dungeon_base::bake::derive_run(ctx).map_err(|e| {
                blocked(format!("{absent}\n    and the record could not be derived either: {e}"))
            })?];
            crate::say!(
                "  entrances: {} derived from this run's spawns, no dungeon.json",
                derived[0].entrances.len()
            );
            &derived[0]
        }
    };
    // `segmentsTotal` is built only inside the foreach over `DungeonBaseEntrances`.
    if record.entrances.is_empty() {
        crate::say!("  no underwater-lab entrance in this world — nothing to spawn");
        return Ok(crate::stagekit::unchanged(ctx));
    }

    let mut context = crate::stagekit::boundary(ctx);
    // Scoped so the sampler's borrow of `context` ends before `apply_all` needs it mutably. The
    // split is faithful, not a convenience: the C# runs every `World.AddPrefab` in one loop after
    // all placement, so no candidate is ever scored against a height map a sibling modified.
    // `resolved` is built inside the scope because it turns `world`'s indices into the ids
    // `dungeon.json` records — after this block nothing borrows `context` and the modifiers can run.
    let (spawns, resolved, origins) = {
        let sampler = context.sampler(slerp::Model::default(), true);
        let mut world = World { prefabs: rules.iter().collect(), links: Vec::new(), sampler };
        let segments = assemble(&mut world, record, ctx.seed)?;
        let spawns: Vec<(usize, Vec3, Quat)> =
            segments.iter().filter_map(|s| s.prefab.map(|p| (p, s.position, s.rotation))).collect();
        let resolved: Vec<score::Actual> = segments
            .iter()
            .map(|s| score::Actual {
                position: s.position,
                rotation: s.rotation,
                prefab_id: s.prefab.map(|p| world.prefabs[p].id),
                link_id: world.link(s).map(|l| l.id),
                score: s.score,
                cost: s.cost,
                floor: s.floor,
            })
            .collect();
        let origins: Vec<Origin> = segments.iter().map(|s| s.origin).collect();
        (spawns, resolved, origins)
    };
    crate::say!("  {} segments, {} spawned", resolved.len(), spawns.len());
    fromto_trace(ctx.debug.dungeon_fromto.as_deref(), &origins)?;

    // The map delta this stage leaves is three `TerrainTopologyAdd`s wide. The segment list is the
    // check that actually constrains the run, so a mismatch is an error rather than a note — a
    // stage that placed the wrong segments must not pass on a thin topology diff.
    // A derived record carries no `segmentsTotal`, because that list *is* the oracle. Comparing
    // against an empty one would read as every segment wrong, or — if the run also placed nothing —
    // as a vacuous pass. The stage's product is the spawned segments, and they are produced either
    // way; `verify.ps1`'s capture-backed rows still score them.
    if record.segments.is_empty() {
        crate::say!("  {} segments spawned, unscored — no dungeon.json for this world", spawns.len());
    } else {
        let summary = score::report(&resolved, &record.segments, links_comparable);
        crate::say!(
            "  segmentsTotal {}/{} exact ({} entrance start segments)",
            summary.matched, summary.total, summary.starts
        );
        if !summary.is_exact() {
            for failure in &summary.failures {
                crate::say!("    {failure}");
            }
            if summary.only_zero_signs {
                crate::runtime::degraded::note(
                    "-0.0",
                    "dungeon.json, whose writer predates NegativeZeroConverter",
                    "every surviving miss is the sign of a zero and nothing else — the port's \
                     value and the game's are equal, so this capture cannot arbitrate which is \
                     right",
                    "score against a capture whose dungeon.json holds a literal -0.0; \
                     1000-12345-full3 and 4500-1337-full2 do, 1000-12345-alpha does not",
                );
            }
            return Err(format!(
                "segmentsTotal mismatch: {}/{} segments exact",
                summary.matched, summary.total
            ));
        }
    }

    // `apply_all` takes the rotation `World.SpawnPrefab` received, which is `AddPrefab`'s
    // `Quaternion.Euler(rotation.eulerAngles)` of the one it was handed — so the round trip belongs
    // HERE, at the site that knows it holds a pre-AddPrefab rotation, not inside `apply_all`. Callers
    // passing a captured spawn transform must not round-trip again.
    let mut maps = terrainmodifier::Maps {
        terrain: &context.terrain,
        height: &mut context.height,
        topology: &mut context.topology,
        splat: &mut context.splat,
        biome: &context.biome,
        // No underwater-lab segment carries a TerrainCarve or a TerrainPlacementBlocked; a modifier
        // that did would be refused rather than silently dropped.
        alpha: None,
        placement: None,
    };
    for (prefab, position, rotation) in &spawns {
        let rot = crate::unity::quat::add_prefab_euler_round_trip(*rotation);
        terrainmodifier::apply_all(&mut maps, &rules[*prefab].modifiers, *position, rot, ONE);
    }
    // `World.AddPrefab("DungeonBase", item2.prefab, item2.position, item2.rotation, Vector3.one)` —
    // the scale is the literal `one` at the call site, not the segment's.
    let added = spawns
        .iter()
        .map(|(prefab, position, rotation)| {
            crate::formats::addprefab::Added::new("DungeonBase", rules[*prefab].id, *position, *rotation, ONE)
        })
        .collect();
    Ok(StageOut { added, ..crate::stagekit::claim(context) })
}

/// `dungeonrules.json` from the run that wrote `run_path` when that capture carries one, and the
/// newest capture that answers otherwise.
///
/// **A `linkId` is a Unity instance id**, handed out per process in load order, so it is comparable
/// only against a `dungeon.json` the same process wrote. `dungeonrules.json` is asset state and was
/// resolved by its own newest-first search, which on any trace carrying neither file picks a
/// *different* capture from the world-keyed `dungeon.json`, making every link id untranslatable.
///
/// Preferring the neighbour is not a tie-break, it is the whole correctness argument, so a fallback
/// to the asset search degrades rather than passing quietly — and `maxCountIdentifier` is still
/// required of it, because a rules dump without links makes `assemble` refuse rather than skip.
fn link_rules_path(trace: &Path, run_path: &Path) -> Result<PathBuf, String> {
    let answers = |path: &Path| crate::formats::runstate::answers_with(path, "\"maxCountIdentifier\"");
    if let Some(beside) = run_path.parent().map(|dir| dir.join("dungeonrules.json")) {
        if beside.is_file() && answers(&beside) {
            return Ok(beside);
        }
    }
    let found = crate::formats::runstate::asset_dump_where(trace, "dungeonrules.json", answers)
        .map_err(blocked)?
        .join("dungeonrules.json");
    crate::runtime::degraded::note(
        "dungeonrules.json",
        "beside the dungeon.json this stage scores against",
        "the rules come from another capture, so every segment's linkId is an instance id from a \
         different process and the link half of the comparison is skipped — position, rotation, \
         prefab, score, cost and floor are still scored",
        "capture dungeonrules.json and dungeon.json in one run",
    );
    Ok(found)
}

/// Prove the resolved `dungeon.json` describes *this* world before the first segment is placed.
///
/// A `DungeonBaseInfo` is not in `landmarks.json`, but the monument it hangs off is, exactly 8 m
/// below it — so each entrance can still be tied to a lab this trace really placed. See
/// [`crate::prefab::dungeon::run`] for the measurement and for what this direction does not prove.
fn check_entrances(
    ctx: &StageCtx,
    run_path: &std::path::Path,
    entrances: &[base_dump::Entrance],
) -> Result<Vec<String>, String> {
    let borrowed: Vec<crate::prefab::dungeon::run::Placement> = entrances
        .iter()
        .map(|e| crate::prefab::dungeon::run::Placement {
            name: e.name.clone(),
            position: e.position,
            rotation: e.rotation,
        })
        .collect();
    let source = run_path.parent().unwrap_or(ctx.trace);
    let mut notes: Vec<String> =
        crate::formats::runstate::borrowed_note(ctx.trace, source, "dungeon.json").into_iter().collect();
    notes.extend(
        crate::prefab::dungeon::run::check_base(&borrowed, ctx.input_dir)?.into_result("base entrances")?,
    );
    if source != ctx.trace {
        notes.extend(
            crate::prefab::dungeon::run::check_source_monuments(ctx.input_dir, source)?
                .into_result("monuments at this boundary")?,
        );
    }
    Ok(notes)
}

/// `MAPX_DUNGEON_FROMTO=<path>` — one line per segment holding the `Quaternion.FromToRotation`
/// arguments that produced its rotation, in `segmentsTotal` order.
///
/// `dungeon.json` carries the game's answer per segment, so pairing the two scores the intrinsic
/// offline, with no capture. See BIT-EXACT-METHOD §3b.
fn fromto_trace(path: Option<&std::path::Path>, origins: &[Origin]) -> Result<(), String> {
    let Some(path) = path else { return Ok(()) };
    let mut text = String::new();
    for (index, o) in origins.iter().enumerate() {
        text.push_str(&format!(
            "{index} {:08x} {:08x} {:08x} {:08x} {:08x} {:08x} {:08x} {:08x} {:08x} {:08x} {}\n",
            o.from.x.to_bits(),
            o.from.y.to_bits(),
            o.from.z.to_bits(),
            o.to.x.to_bits(),
            o.to.y.to_bits(),
            o.to.z.to_bits(),
            o.pre.x.to_bits(),
            o.pre.y.to_bits(),
            o.pre.z.to_bits(),
            o.pre.w.to_bits(),
            u8::from(o.vertical),
        ));
    }
    std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

pub(super) fn blocked(reason: String) -> String {
    format!(
        "GenerateDungeonBase is blocked: {reason}. The stage writes no map of its own — its only \
         output is spawned prefabs — so it cannot be scored from a snapshot pair alone. Re-capture \
         with MAPX_DUNGEON_DUMP=1 (probe/DungeonDump.cs) to get dungeonrules.json and dungeon.json."
    )
}
