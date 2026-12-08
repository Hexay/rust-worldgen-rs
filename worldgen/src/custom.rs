//! RustMaps `CustomMapSettings` → what the generator runs with.
//!
//! A setting lands in one of three places: `world_config` (class A — the game's own `WorldConfig`,
//! so a probe given `world_config_file` is a bit-exact oracle), `stage_overrides` (class B and
//! stage/prefab-field class A, the probe's overrides model — see `custom/overrides.rs`), or `post` (class C, applied after generation by
//! `postprocess`). Anything else is rejected by name. Field map:
//! claude_docs/research/2026-10-26-rustmaps-parity/custom-generator-field-map.md; user guide:
//! docs/guides/CUSTOM-GENERATOR.md.

pub mod adapt;
mod biomes;
pub mod monument;
pub(crate) mod overrides;
pub mod post;
pub mod prefabs;
mod read;
pub mod schema;
pub mod translate;
pub mod validate;

#[cfg(test)]
mod tests;

use crate::formats::json;
use crate::runtime::config::WorldConfig;
use crate::runtime::overrides::Overrides;

pub use post::PostOps;
pub use validate::PlanError;

#[derive(Clone, Debug, PartialEq)]
pub struct CustomPlan {
    /// `World.Config` after the game loads `world_config_file` — what stages read.
    pub world_config: WorldConfig,
    /// The file to hand the game as `+world.configfile` for the same world. Not renormalised:
    /// the game renormalises on load, and doing it twice is not the identity.
    pub world_config_file: WorldConfig,
    /// Stage, prefab and static field writes, in the probe's `mapx-overrides/1` model, so the same
    /// document is the oracle's `-Overrides` file.
    pub stage_overrides: Overrides,
    pub post: PostOps,
}

/// What a plan reads besides the document.
#[derive(Clone, Debug, Default)]
pub struct Context {
    /// Where `customPrefab.id` resolves — see [`adapt::custom_prefab`]. `None` rejects every one.
    pub custom_prefabs: Option<std::path::PathBuf>,
}

/// Parse, translate and validate a `CustomMapSettings` document.
pub fn plan(text: &str, ctx: &Context) -> Result<CustomPlan, PlanError> {
    let value = json::parse(text).map_err(PlanError::Invalid)?;
    let settings = schema::parse(&value).map_err(PlanError::Invalid)?;
    let translation = translate::translate(&settings, ctx);
    if !translation.unsupported.is_empty() {
        return Err(PlanError::Unsupported(translation.unsupported));
    }
    Ok(translation.plan)
}
