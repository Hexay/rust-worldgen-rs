//! `CollateTrainTracks` — a **proven** no-op for the `.map`, like [`super::wire_meshes`].
//!
//! The stage is 130 lines and every one of them operates on `TrainTrackSpline`. Two passes:
//!
//! 1. split a spline wherever one of its interior nodes meets another spline's end, by adding a
//!    second `TrainTrackSpline` **component** to the same GameObject and dividing the point array
//!    between them;
//! 2. join every pair of ends that `NodesConnect` accepts — within 0.1 m and 10 degrees — with
//!    `AddTrackConnection`.
//!
//! `TrainTrackSpline` is a plain `MonoBehaviour`, **not** a `ProceduralObject`, so
//! `ProcessProceduralObjects` never runs anything of its. No terrain map is touched, no prefab is
//! added through `World.AddPrefab`, and no `PathList` is created or modified — the rails in the
//! `.map` are the ones `GenerateRailLayout` already produced, and this stage does not write back to
//! them.
//!
//! What it produces is runtime routing: which track leads to which, and in which orientation, so a
//! train can path across junctions. None of that is serialised.
//!
//! **At size 1000 it is doubly inert** — there are no rails at all, so the `FindObjectsByType` scan
//! finds nothing to collate. The claim here is the stronger one though: it writes nothing at any
//! size, and that is a statement about the source rather than about this world.

use crate::stagekit::{StageCtx, StageOut};

pub(crate) fn run(ctx: &StageCtx) -> Result<StageOut, String> {
    Ok(StageOut {
        height: Some(ctx.input.height.clone()),
        topology: Some(ctx.input.topology.clone()),
        ..StageOut::default()
    })
}
