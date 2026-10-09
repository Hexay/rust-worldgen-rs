//! `GeneratePowerlineTopology` — its `Process` is empty in build 286.
//!
//! ```csharp
//! public class GeneratePowerlineTopology : ProceduralComponent
//! {
//!     public override void Process(uint seed) { }
//! }
//! ```
//!
//! There is no oracle because there is nothing to observe: `-in` and `-out` are byte-identical.
//!
//! It stays registered rather than deleted because the empty body is a fact about *this build*. If
//! a wipe fills it in, this stage starts failing the sweep, which is the outcome we want; a missing
//! registration would go on reporting "not ported" forever.

use crate::stagekit::{StageCtx, StageOut};

pub(crate) fn run(ctx: &StageCtx) -> Result<StageOut, String> {
    // The claim has to be a layer, or the runner scores nothing. Topology is the map the class is
    // named for, handed back exactly as it arrived.
    Ok(StageOut { topology: Some(ctx.input.topology.clone()), ..StageOut::default() })
}
