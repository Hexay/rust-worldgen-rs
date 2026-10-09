//! `GenerateWireMeshes` — a **proven** no-op for the `.map`, not an unported stage.
//!
//! <!-- spec: Assembly-CSharp/GenerateWireMeshes#Process -->
//! ```csharp
//! public override void Process(uint seed)
//! {
//!     TerrainMeta.Path.CreateWires();
//! }
//! ```
//!
//! `TerrainPath.CreateWires` walks the powerline nodes, groups consecutive ones sharing a wire
//! prefab and connection count, and calls `PowerLineWire.Create` per run. What it builds is a
//! `PowerLineWire` component parented under a named GameObject — and `PowerLineWire` is **not** a
//! `ProceduralObject`, so `ProcessProceduralObjects` never sees it. It attaches no `AddToHeightMap`,
//! no `AddToWaterMap` and no `AddToAlphaMap`, spawns no prefab through `World.AddPrefab`, and writes
//! no terrain map directly.
//!
//! So the stage's boundary is byte-identical by construction, and claiming the input unchanged is
//! the correct answer rather than a vacuous one. That distinction is the reason this file exists
//! instead of leaving the stage unported: "not ported" and "ported, and it writes nothing" are
//! different facts about the port, and only one of them is a gap.
//!
//! The wires themselves are real runtime state — they carry power between monuments — but nothing
//! about them is serialised into the `.map`, whose powerline record is the `PathList` the layout
//! stage already produced.

use crate::stagekit::{StageCtx, StageOut};

pub(crate) fn run(ctx: &StageCtx) -> Result<StageOut, String> {
    // Claimed rather than returned as all-`None`, because the runner treats an empty claim as a
    // failure — see `StageOut::is_empty`. Here the claim is the finding.
    Ok(StageOut {
        height: Some(ctx.input.height.clone()),
        topology: Some(ctx.input.topology.clone()),
        ..StageOut::default()
    })
}
