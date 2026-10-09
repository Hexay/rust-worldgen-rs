//! The ported stages: one module per `ProceduralComponent` class, each exposing the `run` that
//! [`registry`] maps the class to. A family the class names group — `Generate{Road,Rail,River}*`,
//! `PlaceDecor*` — is a directory: `GenerateRoadLayout` is `road::layout`.
//!
//! What stages share — the `StageCtx`/`StageOut` contract, paths, A*, the placer, the monument
//! model — is in [`crate::stagekit`], one layer down.

pub mod registry;

pub(crate) mod decor;
pub(crate) mod rail;
pub mod river;
pub(crate) mod road;

pub mod base_layers;
pub(crate) mod cliff_topology;
pub(crate) mod cliffs_uniform;
pub(crate) mod clutter_topology;
pub(crate) mod collate_tracks;
pub(crate) mod dungeon_base;
pub(crate) mod dungeon_grid;
pub mod erosion;
pub(crate) mod erosion_splat;
pub(crate) mod jungle_vines;
pub(crate) mod monument_terrain;
pub(crate) mod ocean_topology;
pub(crate) mod offshore;
pub(crate) mod pathobjects;
pub(crate) mod place_cliffs;
pub(crate) mod powerline_layout;
pub(crate) mod powerline_topology;
pub(crate) mod proc_objects;
pub(crate) mod terrain_mesh;
pub(crate) mod textures;
pub(crate) mod water_treatment_pipes;
pub(crate) mod wire_meshes;
