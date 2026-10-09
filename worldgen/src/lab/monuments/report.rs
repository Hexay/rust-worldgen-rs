//! Output and diagnostics for `worldgen-lab replay`.

use worldgen::stagekit::monument::{self, placement};
use worldgen::{unity::gjk, prefab::terrainanchor, unity};

/// Reduces a distance disagreement to the single OBB pair behind it.
///
/// `minDistanceDifferentType` is a minimum over every already-placed monument, so a stream that
/// says it is one ulp out names a number, not a cause. This walks the same landmarks the stage
/// scored against, prints each squared distance, and marks the one that won — which turns "the
/// stage is one ulp out somewhere" into a two-box case that `worldgen-lab gjk` can ask the game about
/// directly.
pub(super) fn explain_distance(
    at: usize,
    recorded: &[crate::scorestream::Record],
    predicted: &[placement::Scored],
    prefabs: &[placement::Prefab],
    landmarks: &monument::distanceinfo::Placed,
) {
    let (Some(want), Some(got)) = (recorded.get(at), predicted.get(at)) else { return };
    if want.min_different_type.to_bits() == got.min_different_type.to_bits() {
        return;
    }
    let prefab = &prefabs[got.prefab];
    let obb = gjk::Obb::new(got.pos, got.scale, got.rot, prefab.bounds);
    println!("    candidate  pos {:?} rot {:?} scale {:?}", got.pos, got.rot, got.scale);
    println!("    bounds     centre {:?} extents {:?}", prefab.bounds.center, prefab.bounds.extents);

    let mut best = f32::MAX;
    let mut winner = usize::MAX;
    for (i, monument) in landmarks.monuments.iter().enumerate() {
        let sqr = monument.sqr_distance(&obb);
        if sqr < best {
            best = sqr;
            winner = i;
        }
    }
    for (i, monument) in landmarks.monuments.iter().enumerate() {
        let (sqr, walk) = gjk::walk(monument, &obb);
        println!(
            "    landmark {i}  sqrDistance {sqr:e}  sqrt {}  {} iterations, simplex {}{}{}",
            unity::sqrt(sqr),
            walk.iterations,
            walk.size,
            if walk.enclosed { ", enclosed" } else { "" },
            if i == winner { "   <- nearest" } else { "" },
        );
    }
    println!(
        "    want sqrt {} got sqrt {} — the nearest pair is the one to put through `worldgen-lab gjk`",
        want.min_different_type, got.min_different_type
    );
}

/// Reduces an `accepted` disagreement to the gate behind it.
///
/// Every acceptance is one `||` chain, so a flip names no gate on its own — and the two gates that
/// can flip it are the two the score record cannot show, since it stores the *pre-anchor* position.
/// This re-runs the chain for the divergent candidate and prints each gate's working: the anchor
/// band the walk settled on, and the four corner topologies against the tier mask. A gate that
/// passes by a hair is the lead; one that passes by a mile is not.
pub(super) fn explain_accept(
    at: usize,
    recorded: &[crate::scorestream::Record],
    predicted: &[placement::Scored],
    prefabs: &[placement::Prefab],
    sampler: &worldgen::terrain::sample::Sampler,
    filter: &worldgen::prefab::spawnfilter::SpawnFilter,
) {
    let (Some(want), Some(got)) = (recorded.get(at), predicted.get(at)) else { return };
    if want.accepted == got.accepted {
        return;
    }
    let prefab = &prefabs[got.prefab];
    println!("    candidate  pos {:?} rot {:?} scale {:?}", got.pos, got.rot, got.scale);
    println!(
        "    gates      {} terrainFilters, {} anchors, {} terrainChecks, dungeonEntrance {}",
        prefab.terrain_filters.len(),
        prefab.anchors.len(),
        prefab.terrain_checks.len(),
        prefab.dungeon_entrance.is_some(),
    );

    let mut pos = got.pos;
    match terrainanchor::walk(&prefab.anchors, sampler, Some(filter), pos, got.rot, got.scale) {
        terrainanchor::Walk::Empty => println!("    anchors    none — cannot reject"),
        terrainanchor::Walk::FilterReject { at } => {
            println!("    anchors    REJECT — SpawnFilter zero under anchor {at}")
        }
        terrainanchor::Walk::BandCollapse { at, lower, upper } => {
            println!("    anchors    REJECT — band collapsed at anchor {at}, [{lower}, {upper}]")
        }
        terrainanchor::Walk::Band { lower, upper, mean } => {
            pos.y = unity::clamp(mean, lower, upper);
            println!(
                "    anchors    pass — band [{lower}, {upper}] width {}, mean {mean}, y {}",
                upper - lower,
                pos.y
            );
        }
    }

    let corners = monument::checkplacement::corner_topology(
        sampler, prefab.bounds, prefab.tier, pos, got.rot, got.scale, false,
    );
    println!(
        "    corners    {} of 4 match mask {:#x} (min 3) — topology {:#x} {:#x} {:#x} {:#x}",
        corners.matched,
        corners.mask,
        corners.topology[0],
        corners.topology[1],
        corners.topology[2],
        corners.topology[3],
    );
    if let Some(lake) = prefab.lake {
        println!(
            "    lake       pos.y {} + minWaterLevel {} = {} (rejects below 1)",
            pos.y,
            lake.min_water_level,
            pos.y + lake.min_water_level
        );
    }
    println!("    want accepted {} got {}", want.accepted, got.accepted);
}

pub(super) fn short_name(name: &str) -> String {
    name.rsplit('/').next().unwrap_or(name).trim_end_matches(".prefab").to_string()
}

pub(super) fn prefab_ids(
    loaded: &[&worldgen::prefab::monument::MonumentPrefab],
    arranged: &[usize],
) -> Vec<u32> {
    arranged.iter().map(|i| loaded[*i].id).collect()
}

/// `ApplyTerrainAnchors` draws nothing, so the RNG stream cannot see it. Its output is `pos.y`,
/// and the world dump records exactly that for every monument that survived.
///
/// Two ways to reach that `y`, tried in this order. The port's **own** placements are the direct
/// one and the stronger claim, since they carry the whole chain — anchors, `CheckPlacement` and the
/// dungeon-grid snap. That snap is why matching a *candidate* on `x`/`z` is not enough:
/// `DungeonGridInfo.SnapPosition` rewrites x and z after the anchors run, so every
/// `tunnel-entrance` and both harbours land on coordinates no candidate ever had. Falling back to
/// the candidate isolates the anchor gate alone, which is all a truncated replay can answer.
pub(super) fn check_anchors(
    anchors: &[terrainanchor::TerrainAnchor],
    stage: &monument::replay::Stage,
    sampler: &worldgen::terrain::sample::Sampler,
    report: &monument::replay::Report,
    spawned: &[monument::distanceinfo::Spawn],
    placed: &[[f32; 3]],
) -> usize {
    let bits = |value: f32| value.to_bits();
    let mut bad = 0usize;
    println!("  {} placed, {} anchors", placed.len(), anchors.len());
    for want in placed {
        if let Some(spawn) = spawned
            .iter()
            .find(|s| bits(s.position.x) == bits(want[0]) && bits(s.position.z) == bits(want[2]))
        {
            let exact = bits(spawn.position.y) == bits(want[1]);
            bad += usize::from(!exact);
            println!(
                "    ({:.3}, {:.3})  y want {}  got {}  {} (port placement)",
                want[0], want[2], want[1], spawn.position.y,
                if exact { "exact" } else { "MISS" },
            );
            continue;
        }
        let Some(candidate) = report.accepted.iter().find(|c| c.pos.x == want[0] && c.pos.z == want[2]) else {
            println!("    ({}, {}) has no port placement and no candidate with those coordinates", want[0], want[2]);
            bad += 1;
            continue;
        };
        let mut pos = candidate.pos;
        let ok = terrainanchor::apply(anchors, sampler, Some(&stage.filter), &mut pos, candidate.rot, candidate.scale);
        let exact = ok && pos.y.to_bits() == want[1].to_bits();
        bad += usize::from(!exact);
        println!(
            "    ({:.3}, {:.3})  y want {}  got {}{}  {}",
            want[0], want[2], want[1], pos.y,
            if ok { "" } else { " (REJECTED)" },
            if exact { "exact" } else { "MISS" },
        );
    }
    bad
}
