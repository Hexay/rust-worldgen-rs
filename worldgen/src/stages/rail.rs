//! The `GenerateRail*` stages, plus the two non-stage modules only they use: [`common`] (costmap,
//! A* and post-processing shared by branching and siding) and [`junction`] (`RailJunction`).
//! `GenerateRailMeshes` is `road::meshes::rail` — the C# shares the class.

pub(crate) mod branching;
pub(crate) mod common;
pub(crate) mod junction;
pub(crate) mod layout;
pub(crate) mod lift;
pub(crate) mod ring;
pub(crate) mod siding;
pub(crate) mod terrain;
pub(crate) mod texture;
pub(crate) mod topology;
