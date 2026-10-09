//! The bake this order needs, and the `StageOut` it claims.

use crate::stagekit::{StageCtx, StageOut};
use crate::prefab::terrainplacement::bake::{self, Textures};
use crate::prefab::terrainplacement::maps::Maps;
use crate::prefab::terrainplacement::{self, TerrainPlacement};

use super::{roadside, Placement};

/// The `Road` claim, which only `PlaceMonumentsRoadside` ever makes.
///
/// `Straighten` rewrites the spline the `.map` then serialises, so a monument placed on a bend
/// flattens that bend — the roads are an output of this stage, not just an input. Every other
/// instance claims no path at all.
pub(super) fn roads(selected: &Option<roadside::Selected>) -> Vec<(&'static str, Vec<crate::stagekit::path::PathList>)> {
    match selected.as_ref().and_then(|s| s.roads.clone()) {
        Some(roads) => vec![("Road", roads)],
        None => Vec::new(),
    }
}

/// Opens the bake and loads what this order asks for.
///
/// An order whose placements are all inert needs no artefact at all, which is what keeps the two
/// modifier-only instances runnable on a machine that has never built one. Otherwise a missing
/// artefact is the blocked report, naming the guids and the footprint rather than only failing.
pub(super) fn load_textures(
    placed: &[Placement],
    placements: &[Vec<TerrainPlacement>],
    wanted: &[(&str, &str)],
    ctx: &StageCtx,
) -> Result<Textures, String> {
    if wanted.is_empty() {
        return Ok(Textures::default());
    }
    let artefact = bake::artefact(&ctx.inputs.bakes)?;
    if !artefact.exists() {
        let (monument, placement) = placed
            .iter()
            .zip(placements)
            .flat_map(|(m, ps)| ps.iter().map(move |p| (m, p)))
            .find(|(_, p)| !p.writes().is_empty())
            .ok_or("a texture is wanted but no placement writes")?;
        return Err(format!(
            "{}: {}\n  no bake at {} — build one with tools/placementbake, see docs/guides/PLACEMENT-BAKE.md",
            monument.name,
            blocked(ctx, placement, monument),
            artefact.display()
        ));
    }
    Textures::load(&artefact, wanted)
}

/// Every layer the placement and modifier rules can reach, not only the ones this instance moves:
/// claiming the ones it should leave alone is what turns "it should only move topology here" into
/// something the runner measures. A layer the boundary did not capture is dropped rather than
/// claimed empty — the runner would otherwise diff a zero-length map against nothing.
pub(super) fn claim(ctx: &StageCtx, maps: Maps) -> StageOut {
    if let Some(dir) = ctx.debug.stage_dump.as_deref() {
        let _ = std::fs::create_dir_all(dir);
        let _ = std::fs::write(dir.join("height.bin"), crate::terrain::maps::to_bytes_i16(&maps.height));
        let _ = std::fs::write(dir.join("splat.bin"), &maps.splat);
        let _ = std::fs::write(
            dir.join("topology.bin"),
            maps.topology.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>(),
        );
        if let Some(trace) = &maps.height_trace {
            let bytes: Vec<u8> =
                trace.iter().flatten().flat_map(|v| v.to_bits().to_le_bytes()).collect();
            let _ = std::fs::write(dir.join("heighttrace.bin"), bytes);
        }
        let modifiers = crate::prefab::terrainmodifier::trace::take();
        if !modifiers.is_empty() {
            let bytes: Vec<u8> =
                modifiers.iter().flatten().flat_map(|v| v.to_bits().to_le_bytes()).collect();
            let _ = std::fs::write(dir.join("modtrace.bin"), bytes);
        }
    }
    let some = |v: Vec<u8>| (!v.is_empty()).then_some(v);
    StageOut {
        topology: Some(maps.topology),
        height: Some(maps.height),
        biome: some(maps.biome),
        splat: some(maps.splat),
        alpha: some(maps.alpha),
        ..Default::default()
    }
}

/// The blocked report: which textures the bake has to supply, by guid, and the cell box the stamp
/// would cover. The footprint is the part that is checkable today — every cell the capture shows
/// changed at this order has to fall inside it, which tests `Matrix4x4::TRS` without needing a
/// single pixel.
fn blocked(
    ctx: &StageCtx,
    placement: &terrainplacement::TerrainPlacement,
    monument: &Placement,
) -> String {
    let needed: Vec<String> = placement
        .required_guids()
        .into_iter()
        .map(|(slot, guid)| format!("{slot} {guid}"))
        .collect();
    let frame = terrainplacement::apply::Frame::new(
        placement,
        monument.position,
        monument.rotation,
        monument.scale,
        ctx.switches.wtl_exact,
    );
    let box_ = |res: i32| match terrainplacement::apply::footprint(&frame, ctx.terrain, res) {
        Some((x0, x1, z0, z1)) => format!("res {res} x {x0}..{x1} z {z0}..{z1}"),
        None => format!("res {res} rasterises nothing"),
    };
    format!(
        "{:?} TerrainPlacement needs {} baked textures this port has no bake for:\n    {}\n  \
         footprint: {}; {}",
        placement.kind,
        needed.len(),
        needed.join("\n    "),
        box_(ctx.terrain.height_res),
        box_(ctx.terrain.splat_res)
    )
}
