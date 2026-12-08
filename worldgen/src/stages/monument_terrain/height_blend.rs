//! Fills [`HeightBlend`] on each selected prefab: the stage's mask plus every placement's blend
//! cells, built from the placement bake's raw `blendmap` alpha.

use crate::prefab::terrainplacement::{self, bake, blend::BlendCells, TerrainPlacement};
use crate::stagekit::monument::placement::HeightBlend;
use crate::stagekit::monument::stage::Loaded;
use crate::stagekit::StageCtx;

/// `PlaceMonuments.BlendTopologyNot` (default `River`). Absent from captures older than the gate,
/// which had no such test, so absent reads as 0 and the gate never fires.
pub(super) fn mask_of(ctx: &StageCtx) -> Result<i32, String> {
    match ctx.fields.get("BlendTopologyNot").and_then(crate::formats::json::Value::string) {
        None => Ok(0),
        Some(text) => crate::terrain::flags::parse(text, &crate::terrain::flags::TOPOLOGIES),
    }
}

pub(super) fn attach(ctx: &StageCtx, loaded: &mut Loaded, mask: i32) -> Result<(), String> {
    if mask == 0 {
        return Ok(());
    }
    let per_member: Vec<Vec<TerrainPlacement>> = loaded
        .loaded
        .iter()
        .map(|prefab| {
            terrainplacement::read(prefab.rules.get("terrainPlacements").map(Vec::as_slice).unwrap_or_default())
                .map_err(|e| format!("{}: {e}", prefab.name))
        })
        .collect::<Result<_, _>>()?;
    let wanted: Vec<(&str, &str)> = per_member
        .iter()
        .flatten()
        .flat_map(TerrainPlacement::required_guids)
        .filter(|(slot, _)| *slot == "blendmap")
        .collect();
    let textures = if wanted.is_empty() {
        bake::Textures::default()
    } else {
        bake::Textures::load(&bake::artefact(&ctx.inputs.bakes)?, &wanted)?
    };
    let cells: Vec<Vec<BlendCells>> = per_member
        .iter()
        .map(|placements| {
            placements
                .iter()
                .filter_map(|p| {
                    let blend = (!p.guids.blendmap.is_empty()).then(|| textures.get(&p.guids.blendmap)).flatten();
                    BlendCells::new(p, blend)
                })
                .collect()
        })
        .collect();
    for (prefab, &member) in loaded.prefabs.iter_mut().zip(&loaded.arranged) {
        prefab.height_blend = Some(HeightBlend { mask, placements: cells[member].clone() });
    }
    Ok(())
}
