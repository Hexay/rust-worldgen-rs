use crate::stagekit::path::PathList;

/// What one stage hands a later one that is in no snapshot layer, carried by the walk.
///
/// Both members are the trace-free route only: their consumers re-derive from the capture whenever
/// it holds the producer's `-in` boundary, and read these only when there is no capture at all.
/// Empty for `stage`, which runs one stage per process against its own boundary.
#[derive(Default)]
pub struct Handoff {
    /// `GenerateErosion`'s delta map, for `GenerateErosionSplat` 120 orders later.
    ///
    /// **The game does exactly this** — `GenerateErosion` writes it to a static and
    /// `GenerateErosionSplat` reads it out of `splatPaintingData`. The splat stage normally
    /// re-derives it by re-running erosion from the `GenerateErosion-in` snapshot, which is
    /// reproducible from committed bytes; with no capture there is no such snapshot. Set only by an
    /// erosion run with no capture (see [`super::StageOut::erosion_delta`]) and kept until replaced.
    ///
    /// The angle map is not handed over: the splat stage recomputes every interior cell and erosion
    /// never writes the edges, so what it would receive is all zeros — see `erosion::Output::angle`.
    pub(crate) erosion_delta: Option<Vec<f32>>,
    /// The rivers and height map `GenerateRiverMeshes` saw, for the later stages that raycast its
    /// colliders, which are baked there, never rebuilt, and in no snapshot at any order.
    ///
    /// Recorded by the walk *before* the stage runs, so a river-mesh stage that then fails (no
    /// template bake) still hands its rivers on. Replaced at every `GenerateRiverMeshes`, rivers or
    /// not. See `river::meshes::seen`.
    pub(crate) rivers: Option<RiversSeen>,
}

#[derive(Clone)]
pub struct RiversSeen {
    pub(crate) rivers: Vec<PathList>,
    pub(crate) height: Vec<i16>,
}
