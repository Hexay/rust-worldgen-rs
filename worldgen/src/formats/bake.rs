//! Readers for the `tools/prefabbake` / `tools/placementbake` artefacts, one per
//! [`crate::runtime::inputs::Bakes`] field.
//!
//! The readers whose records are a prefab's or a stage's own types live beside those types:
//!
//! - `footprints` — [`crate::prefab::terrainfootprint::bake`]
//! - `env_volumes` — [`crate::prefab::envvolume::bake`]
//! - `dungeon_base` — [`crate::stages::dungeon_base::bake`]
//! - `dungeon_parts` — [`crate::stagekit::dungeon::bake`]
//! - `placements` (`TerrainPlacement` textures) — [`crate::prefab::terrainplacement::bake`]

pub mod fields;
pub(crate) mod height_maps;
pub(crate) mod path_meshes;
pub mod placements;
