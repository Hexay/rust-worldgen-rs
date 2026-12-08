//! Which ported stage answers to which `ProceduralComponent` class.
//!
//! Looked up by the class name in the trace's `stages.jsonl` rather than by order: order is a
//! property of the capture, not of the code — it shifts with world size (`CollateTrainTracks` is
//! 353 at size 1000 and 6425 at 4500) and with the build.
//!
//! `all()` is append-only ON PURPOSE. One stage per line, added at the end, so parallel work
//! merges without conflict; a match arm or a mid-file edit would not. Keep it alphabetical only
//! within a run of additions — do not re-sort the list to tidy it, that is what creates conflicts.
//!
//! The contract the table's `run`s share — `StageCtx`, `StageOut`, `UNTESTABLE` — is in
//! [`crate::stagekit`].

use crate::stagekit::{StageCtx, StageOut};

/// The one stage that reads the walk's spawns and mesh chunks with no boundary fallback, so every
/// walk threads them to it — see `pipeline::walk::Source::threads`.
pub const PROCEDURAL_OBJECTS: &str = "ProcessProceduralObjects";
/// The stages whose `StageOut::procedural` is non-empty (`river/meshes.rs`, and `road/meshes.rs` for
/// both rails and roads). Missing one shows as a height miss at 4500 only.
pub const MESH_STAGES: [&str; 3] = [RIVER_MESHES, "GenerateRailMeshes", "GenerateRoadMeshes"];
/// The stage whose input the walk records into [`crate::stagekit::Handoff::rivers`].
pub(crate) const RIVER_MESHES: &str = "GenerateRiverMeshes";

pub struct StageImpl {
    /// The `type` field in `stages.jsonl`, unqualified — e.g. `GenerateRoadTopology`.
    pub(crate) class: &'static str,
    /// `Description` in the stage's fields, when one class has several scene instances that need
    /// different code paths. `None` means the implementation handles every instance of the class.
    pub(crate) description: Option<&'static str>,
    pub run: fn(&StageCtx) -> Result<StageOut, String>,
}

/// Every ported stage. APPEND to the end; do not re-sort.
pub(crate) fn all() -> Vec<StageImpl> {
    vec![
        StageImpl { class: "GenerateRoadMeshes", description: None, run: super::road::meshes::road },
        StageImpl { class: "GenerateRailMeshes", description: None, run: super::road::meshes::rail },
        StageImpl { class: "GenerateWireMeshes", description: None, run: super::wire_meshes::run },
        StageImpl { class: "GenerateRiverMeshes", description: None, run: super::river::meshes::run },
        StageImpl { class: "CollateTrainTracks", description: None, run: super::collate_tracks::run },
        StageImpl { class: "GenerateOceanTopology", description: None, run: super::ocean_topology::run },
        StageImpl { class: "GenerateCliffTopology", description: None, run: super::cliff_topology::run },
        StageImpl { class: "GenerateErosionSplat", description: None, run: super::erosion_splat::run },
        StageImpl { class: "GenerateClutterTopology", description: None, run: super::clutter_topology::run },
        StageImpl { class: "GenerateRiverTopology", description: None, run: super::river::topology::run },
        StageImpl { class: "GenerateRiverTexture", description: None, run: super::river::texture::run },
        StageImpl { class: "GenerateRailRing", description: None, run: super::rail::ring::run },
        StageImpl { class: "GenerateRoadRing", description: None, run: super::road::ring::run },
        StageImpl { class: "GenerateRoadTopology", description: None, run: super::road::topology::run },
        StageImpl { class: "GenerateRailTopology", description: None, run: super::rail::topology::run },
        StageImpl { class: "GenerateRailBranching", description: None, run: super::rail::branching::run },
        StageImpl { class: "GenerateRailSiding", description: None, run: super::rail::siding::run },
        StageImpl { class: "GenerateRoadTexture", description: None, run: super::road::texture::run },
        StageImpl { class: "GenerateRailTexture", description: None, run: super::rail::texture::run },
        StageImpl { class: "GenerateRiverTerrain", description: None, run: super::river::terrain::run },
        StageImpl { class: "GenerateRailTerrain", description: None, run: super::rail::terrain::run },
        StageImpl { class: "GenerateRoadLayout", description: None, run: super::road::layout::run },
        StageImpl { class: "GenerateRoadTerrain", description: None, run: super::road::terrain::run },
        StageImpl { class: "GeneratePowerlineLayout", description: None, run: super::powerline_layout::run },
        StageImpl { class: "GenerateRailLayout", description: None, run: super::rail::layout::run },
        StageImpl { class: "GenerateErosion", description: None, run: super::erosion::stage::run },
        StageImpl { class: "GeneratePowerlineTopology", description: None, run: super::powerline_topology::run },
        StageImpl { class: "GenerateHeight", description: None, run: super::base_layers::height },
        StageImpl { class: "GenerateBiome", description: None, run: super::base_layers::biome },
        StageImpl { class: "GenerateTopology", description: None, run: super::base_layers::topology },
        StageImpl { class: "GenerateSplat", description: None, run: super::base_layers::splat },
        StageImpl { class: "GenerateRiverLayout", description: None, run: super::river::layout::stage::run },
        StageImpl { class: "PlaceJungleVines", description: None, run: super::jungle_vines::run },
        StageImpl { class: "PlaceRiverObjects", description: None, run: super::pathobjects::river },
        StageImpl { class: "PlaceRoadObjects", description: None, run: super::pathobjects::road },
        StageImpl { class: "PlacePowerlineObjects", description: None, run: super::pathobjects::powerline },
        StageImpl { class: "PlaceWaterTreatmentPipes", description: None, run: super::water_treatment_pipes::run },
        // The terrain-application half of PlaceMonuments, per instance. Registered by Description
        // rather than for the class: every other instance places a prefab carrying a
        // TerrainPlacement whose maps are baked textures, which no capture holds — see
        // stages/monument_terrain.rs.
        StageImpl { class: "PlaceMonuments", description: Some("Lighthouses"), run: super::monument_terrain::run },
        StageImpl { class: "PlaceMonuments", description: Some("Underwater Labs"), run: super::monument_terrain::run },
        StageImpl { class: "PlaceMonuments", description: Some("Mountains"), run: super::monument_terrain::run },
        StageImpl { class: "PlaceMonuments", description: Some("Fishing Villages"), run: super::monument_terrain::run },
        StageImpl { class: "PlaceMonuments", description: Some("Jungle Swamps"), run: super::monument_terrain::run },
        StageImpl { class: "PlaceMonuments", description: Some("Lakes"), run: super::monument_terrain::run },
        StageImpl { class: "PlaceMonuments", description: Some("Tunnel Entrances"), run: super::monument_terrain::run },
        // These eleven need `placement-matrices.json` for the transform the game used — see
        // stages/monument_terrain.rs.
        StageImpl { class: "PlaceMonuments", description: Some("Canyons"), run: super::monument_terrain::run },
        StageImpl { class: "PlaceMonuments", description: Some("Oasis"), run: super::monument_terrain::run },
        StageImpl { class: "PlaceMonuments", description: Some("Harbors"), run: super::monument_terrain::run },
        StageImpl { class: "PlaceMonuments", description: Some("Desert Military"), run: super::monument_terrain::run },
        StageImpl { class: "PlaceMonuments", description: Some("Arctic Bases"), run: super::monument_terrain::run },
        StageImpl { class: "PlaceMonuments", description: Some("Main Monuments"), run: super::monument_terrain::run },
        StageImpl { class: "PlaceMonuments", description: Some("Tiny Monuments"), run: super::monument_terrain::run },
        StageImpl { class: "PlaceMonuments", description: Some("Jungle Ruins"), run: super::monument_terrain::run },
        StageImpl { class: "PlaceMonuments", description: Some("Swamps"), run: super::monument_terrain::run },
        StageImpl { class: "PlaceMonuments", description: Some("Ice Lakes"), run: super::monument_terrain::run },
        StageImpl { class: "PlaceMonuments", description: Some("Caves"), run: super::monument_terrain::run },
        StageImpl { class: "PlaceMonumentsOffshore", description: None, run: super::offshore::run },
        // PlaceMonumentsRoadside derives from PlaceMonuments and its terrain half is the same code:
        // World.AddPrefab -> SpawnPrefab -> ApplyTerrainPlacements + ApplyTerrainModifiers, over the
        // monuments this stage added. monument_terrain::run takes those from the snapshot pair's
        // landmarks.json, so it needs nothing this stage does differently — the roadside SELECTION
        // is the part that differs, and this row does not claim it.
        StageImpl { class: "PlaceMonumentsRoadside", description: None, run: super::monument_terrain::run },
        // A monument_terrain row scored without placement-matrices.json in the trace warns, falls
        // back and fails rather than passing vacuously.
        //
        // Never re-register a class already listed: `find` returns the *first* match.
        //
        // Both NOMOVE, so they SKIP as VACUOUS — registered for the `.map` writer path, not coverage.
        StageImpl { class: "GenerateTextures", description: None, run: super::textures::run },
        StageImpl { class: "GenerateTerrainMesh", description: None, run: super::terrain_mesh::run },
        StageImpl { class: "PlaceDecorWhiteNoise", description: None, run: super::decor::whitenoise::run },
        StageImpl { class: "PlaceDecorValueNoise", description: None, run: super::decor::valuenoise::run },
        // `PlaceDecorUniform` is the BASE class; its subclasses (above) call `decor::uniform::run_with`
        // with their `IsValidLocation`. `find` matches on the class string, and the trace spells a
        // derived stage by its own name, so these lines do not shadow one another.
        StageImpl { class: "PlaceDecorUniform", description: None, run: super::decor::uniform::run },
        StageImpl { class: "PlaceCliffsUniform", description: None, run: super::cliffs_uniform::run },
        StageImpl { class: "PlaceCliffs", description: None, run: super::place_cliffs::run },
        StageImpl { class: "GenerateDungeonBase", description: None, run: super::dungeon_base::run },
        StageImpl { class: "GenerateDungeonGrid", description: None, run: super::dungeon_grid::run },
        // Alpha layer only — `AddToAlphaMap` is the one of the four ProceduralObject subclasses that
        // needs no PhysX, so the returned StageOut claims `alpha` and nothing else. The height half
        // is not unexamined, it is a different piece of work: `crate::unity::physx` reads its mesh and
        // per-cell hit oracle. Do not confuse the two modules.
        StageImpl { class: "ProcessProceduralObjects", description: None, run: super::proc_objects::run },
        StageImpl { class: "GenerateRailLift", description: None, run: super::rail::lift::run },
    ]
}

/// The implementation for a class, preferring one that names this instance's `Description`.
pub fn find(class: &str, description: Option<&str>) -> Option<StageImpl> {
    let stages = all();
    let exact = stages
        .iter()
        .position(|s| s.class == class && s.description.is_some() && s.description == description);
    let general = stages.iter().position(|s| s.class == class && s.description.is_none());
    exact.or(general).map(|i| all().swap_remove(i))
}
