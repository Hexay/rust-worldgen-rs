//! The setup and claim every decor-folder placer stage shares: `PlaceDecorUniform`,
//! `PlaceDecorWhiteNoise`, `PlaceDecorValueNoise`, `PlaceCliffsUniform` and `PlaceCliffs`.
//!
//! The rules come from the build-matched `decor.json` ([`sibling_dump`]), never the `assetrules`
//! merge: that merge is first-wins across builds, so it can hand one build's rules to another
//! build's world.

use super::{decor_claim, footprints, load_prefabs, resource_folder, sibling_dump, Placed, Prefab};
use crate::prefab::terrainfootprint::Footprint;
use crate::stagekit::{StageCtx, StageOut};
use crate::terrain::context::Context;

pub(crate) struct Decor {
    pub(crate) folder: String,
    pub(crate) prefabs: Vec<Prefab>,
}

impl Decor {
    /// The stage's `ResourceFolder`, loaded; `None` when the prefab filter empties it, where every
    /// one of these stages returns before its first draw. Claim [`crate::stagekit::unchanged`] then.
    pub(crate) fn load(ctx: &StageCtx) -> Result<Option<Decor>, String> {
        let folder = resource_folder(ctx.fields)?.to_string();
        let rules = sibling_dump(ctx.trace, ctx.inputs.rules_pin(), "decor.json")?;
        let prefabs = load_prefabs(&rules, &folder, &ctx.inputs.config)?;
        if prefabs.is_empty() {
            crate::say!("  every prefab in {folder} is filtered out");
            return Ok(None);
        }
        Ok(Some(Decor { folder, prefabs }))
    }

    /// `  N prefabs from <folder>, <detail>, world seed W`.
    pub(crate) fn print_header(&self, ctx: &StageCtx, detail: std::fmt::Arguments) {
        crate::say!(
            "  {} prefabs from {}, {detail}, world seed {}",
            self.prefabs.len(),
            self.folder,
            ctx.world_seed,
        );
    }

    /// The prefabs' footprints and a fresh boundary to place into. Prints the footprint line.
    pub(crate) fn footprints_and_boundary(&self, ctx: &StageCtx) -> Result<(Vec<Option<Footprint>>, Context), String> {
        Ok((footprints(ctx, self.prefabs.iter().map(|p| p.name.as_str()))?, crate::stagekit::boundary(ctx)))
    }

    /// The four modifier maps plus `World.AddPrefab("Decor", …)` for every placement.
    pub(crate) fn claim(&self, context: Context, placed: &[Placed]) -> StageOut {
        StageOut { added: decor_claim(&self.prefabs, placed), ..crate::stagekit::claim(context) }
    }
}
