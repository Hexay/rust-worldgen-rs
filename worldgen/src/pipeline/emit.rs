//! A walk's state as `.map` records.

use crate::terrain::context::Context;
use crate::formats::mapfile;
use crate::terrain::maps;
use crate::stagekit::path::PathList;

use super::walk::Walk;
use super::Outcome;

/// The seven `World` layers by name, as the `.map` stores them. `terrain` is empty when the walk
/// never passed `GenerateTerrainMesh` — see [`Walk::terrain_layer`].
pub fn layers(state: &Context, terrain: Option<Vec<u8>>) -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("terrain", terrain.unwrap_or_default()),
        ("height", maps::to_bytes_i16(&state.height)),
        ("splat", state.splat.clone()),
        ("biome", state.biome.to_vec()),
        ("topology", state.topology.iter().flat_map(|v| v.to_le_bytes()).collect()),
        ("alpha", state.alpha.clone().unwrap_or_default()),
        ("water", state.water.as_ref().map(|w| maps::to_bytes_i16(w)).unwrap_or_default()),
    ]
}

/// One path as `PathData`. Every field `PathData` holds, `PathList` carries; the nodes are the
/// interpolator's own points.
pub fn path_data(list: &PathList) -> mapfile::PathData {
    mapfile::PathData {
        name: list.name.clone(),
        spline: list.spline,
        start: list.start,
        end: list.end,
        width: list.width,
        inner_padding: list.inner_padding,
        outer_padding: list.outer_padding,
        inner_fade: list.inner_fade,
        outer_fade: list.outer_fade,
        random_scale: list.random_scale,
        mesh_offset: list.mesh_offset,
        terrain_offset: list.terrain_offset,
        splat: list.splat,
        topology: list.topology,
        hierarchy: list.hierarchy,
        nodes: list.path.points.iter().map(|p| mapfile::Vector { x: p.x, y: p.y, z: p.z }).collect(),
    }
}

/// Why the bytes [`map`] would write are not the game's map, or empty when nothing is missing.
///
/// `Idle` does not count: the capture proves the game wrote nothing at those orders, so the emitted
/// bytes are the same either way and calling the run incomplete is false.
pub(crate) fn gaps(walk: &Walk, outcomes: &[Outcome]) -> Vec<String> {
    let mut gaps = Vec::new();
    let incomplete =
        outcomes.iter().filter(|o| !matches!(o, Outcome::Ran(_) | Outcome::Idle(_))).count();
    if incomplete > 0 {
        gaps.push(format!("{incomplete} stages did not run"));
    }
    if walk.terrain_layer.is_none() {
        gaps.push("no terrain layer — the walk never ran GenerateTerrainMesh".into());
    }
    gaps
}

/// The whole `.map` for a walk's state.
///
/// `timestamp_ms` is `DateTimeOffset.Now` at save time, so a byte-exact rebuild has to be TOLD it —
/// nothing in a seed determines it.
pub(crate) fn map(mut walk: Walk, size: u32, timestamp_ms: i64) -> mapfile::Map {
    let mut world = mapfile::WorldData { size, ..Default::default() };
    for (name, data) in layers(&walk.state, walk.terrain_layer.take()) {
        world.maps.push(mapfile::MapData { name: name.to_string(), data });
    }
    for added in &walk.prefabs {
        world.prefabs.push(added.to_map());
    }
    // Family order is the save's, not the walk's: `WorldSetup` appends Roads, Rivers, Powerlines,
    // Rails just before `Serialization.Save` (WorldSetup.cs:393).
    const SAVE_ORDER: [&str; 4] = ["Road", "River", "Powerline", "Rail"];
    let rank = |family: &str| SAVE_ORDER.iter().position(|f| *f == family).unwrap_or(SAVE_ORDER.len());
    let mut families: Vec<_> = walk.paths.iter().collect();
    families.sort_by_key(|(family, _)| rank(family));
    for (_, lists) in families {
        world.paths.extend(lists.iter().map(path_data));
    }
    mapfile::Map { version: mapfile::CURRENT_VERSION, timestamp_ms, world }
}
