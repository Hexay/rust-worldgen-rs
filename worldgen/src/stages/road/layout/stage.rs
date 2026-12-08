use super::generate;
use crate::formats::json::Value;
use crate::stagekit::path::PathList;
use crate::stagekit::path::dump::Procgen;
use crate::unity::slerp;
use crate::stagekit::monument::connects;
use crate::stagekit::pathfinder::{point, Point};
use crate::stagekit::{StageCtx, StageOut};

pub(crate) fn run(ctx: &StageCtx) -> Result<StageOut, String> {
    let road_type = ctx
        .fields
        .get("RoadType")
        .and_then(Value::string)
        .ok_or("GenerateRoadLayout: stage record has no RoadType")?
        .to_string();

    let sampler = ctx.input.sampler(slerp::Model::default(), true);
    let cells = ctx.terrain.splat_len();
    let mut placement = ctx.input.placement.clone().unwrap_or_else(|| vec![false; cells]);

    let (prior, chains) = prior_roads(ctx)?;

    let config = &ctx.inputs.config;
    let enabled = match road_type.as_str() {
        "Trail" => config.trails,
        _ => config.side_roads,
    };
    let (roads, new_chains) = if enabled {
        let monuments = connects::read(ctx)?;
        generate(&sampler, &placement, ctx.seed, &road_type, &monuments, prior.len(), &chains)
    } else {
        (Vec::new(), Vec::new())
    };
    for road in &roads {
        road.adjust_placement_map(20.0, ctx.terrain, slerp::Model::default(), &mut placement);
    }

    // The chains are re-emitted for the same reason the paths are: this instance claims every road
    // of its kind, so a later stage seeding from `procgen` must find the earlier passes' cells here
    // too, not only the ones this pass built.
    let mut procgen: Vec<(String, Vec<[i32; 2]>)> = prior
        .iter()
        .filter_map(|list| ctx.procgen_of(&list.name).map(|nodes| (list.name.clone(), nodes)))
        .collect();
    procgen.extend(new_chains);

    // `TerrainMeta.Path.Roads` at the -out boundary is what was already there plus what this
    // instance added — the trail pass has to re-emit the road pass's output to line up by index.
    let paths = prior.into_iter().chain(roads).collect();
    Ok(StageOut {
        placement: Some(placement),
        paths: vec![("Road", paths)],
        procgen,
        ..StageOut::default()
    })
}

/// The roads `TerrainMeta.Path.Roads` already held: every one of them as a pass-through of the
/// `-out` claim, and the `ProcgenStartNode` chains among them as the cells this stage seeds its
/// target list from. `GenerateRoadRing`'s chain is one of these, and only the dumped chain gives
/// it — a smoothed, resampled path does not determine the integer cells it came from.
fn prior_roads(ctx: &StageCtx) -> Result<(Vec<PathList>, Vec<Vec<Point>>), String> {
    // A missing paths.json means the probe dumped no paths at this boundary, which at the road
    // stages is the same thing as there being none — size 1000 reaches order 69 with no path at all.
    let entries = crate::stagekit::path::dump::read(ctx.input_dir, "Road").unwrap_or_default();
    if entries.is_empty() {
        // With no boundary to read, the roads an earlier stage produced in THIS run are the prior
        // set. Claiming them matters even when this stage adds nothing: a stage claims every path
        // of its kind, so the last claim of `Road` is that kind's final state — returning an empty
        // list here erases the trunk road `GenerateRoadLayout` just built.
        //
        // The chains come from `StageCtx::procgen` — the cells the port's own PathFinder built each
        // road from, carried because a resampled `PathList` does not determine the cells it came
        // from. A road whose chain was never recorded contributes no anchors rather than an empty
        // set: seeding from an empty list redirects the route and still looks plausible, which is
        // the same reason the captured path refuses on `Procgen::Unrecorded`.
        let carried: Vec<PathList> = ctx
            .paths
            .iter()
            .filter(|(kind, _)| *kind == "Road")
            .flat_map(|(_, lists)| lists.clone())
            .collect();
        let chains = carried
            .iter()
            .filter_map(|list| ctx.procgen_of(&list.name))
            .map(|nodes| nodes.iter().map(|cell| point(cell[0], cell[1])).collect())
            .collect();
        return Ok((carried, chains));
    }

    let mut chains = Vec::new();
    for entry in &entries {
        match &entry.procgen {
            Procgen::Absent => continue,
            Procgen::Nodes(nodes) => {
                chains.push(nodes.iter().map(|cell| point(cell[0], cell[1])).collect())
            }
            // Refuse rather than silently seed from an empty anchor list: at 4500 that redirects
            // every route and still produces a plausible-looking road network.
            Procgen::Unrecorded => {
                return Err(format!(
                    "{} carries no procgenNodes for {}, so the PathFinder.Node chain this stage \
                     seeds from is not in the capture; re-capture the trace with a PathDump.cs \
                     that writes it",
                    ctx.input_dir.join("paths.json").display(),
                    entry.name
                ))
            }
        }
    }
    Ok((ctx.paths_of("Road")?, chains))
}
