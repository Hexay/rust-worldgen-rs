//! `PlaceMonuments` and `PlaceMonumentsRoadside`: the rule records, the attempt loop and its gates,
//! and the replay against a recorded draw stream. The stages themselves are in
//! `stages::{monument_terrain, offshore}`; the monument
//! prefab record they load is `prefab::monument`.

pub mod boatpath;
pub mod checkplacement;
pub(crate) mod connects;
pub(crate) mod curve;
pub mod distanceinfo;
pub mod landmarks;
pub mod placement;
pub(crate) mod preventbuilding;
pub mod replay;
pub(crate) mod roadside;
pub mod rules;
pub(crate) mod score;
pub mod stage;
pub mod stream;
