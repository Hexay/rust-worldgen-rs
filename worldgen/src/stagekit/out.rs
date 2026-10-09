use crate::stagekit::path::PathList;

/// What a stage claims to have written. Only `Some` layers are diffed — a stage that does not
/// touch the biome map should not have to reproduce it.
///
/// An all-`None` return is treated as a failure by the runner, not a pass. Nine stages are ~0 ms
/// at size 1000 with input and output byte-identical, so "wrote nothing" and "correct" are
/// indistinguishable there; a port must claim something to be scored.
#[derive(Default)]
pub struct StageOut {
    pub height: Option<Vec<i16>>,
    pub biome: Option<Vec<u8>>,
    pub topology: Option<Vec<i32>>,
    pub splat: Option<Vec<u8>>,
    pub water: Option<Vec<i16>>,
    pub alpha: Option<Vec<u8>>,
    pub placement: Option<Vec<bool>>,
    /// `AddToHeightMap` objects this stage created at runtime — the mesh stages, which write no
    /// layer at all and whose whole effect arrives when `ProcessProceduralObjects` runs them.
    ///
    /// Accumulated across the walk and never replaced, unlike [`Self::paths`]: each mesh stage adds
    /// its own chunks and none of them supersedes another's, so a stage claiming this kind is
    /// claiming only what it built.
    pub procedural: Vec<crate::unity::physx::Placed>,
    /// What a layout stage produces: one entry per `PathDump` kind it wrote. The kinds are
    /// **singular** as `paths.json` spells them — `"River"`, `"Road"`, `"Rail"`, `"Powerline"` —
    /// and `path::dump::read` matches the string literally, so a plural silently reads zero paths.
    ///
    /// Claim EVERY path of that kind present in the `-out` snapshot, not only the ones your stage
    /// added: `diff` compares per index and reports a count mismatch otherwise — e.g.
    /// `GenerateRailLayout` returns its own rails plus the ring's, untouched.
    pub paths: Vec<(&'static str, Vec<PathList>)>,
    /// `PathList.ProcgenStartNode` — the integer `PathFinder.Node` cells a route was built from,
    /// keyed by path name, in the same `[x, y]` shape `paths.json` records as `procgenNodes`.
    ///
    /// **A resampled `PathList` cannot recover these.** Smoothing and resampling destroy the cell
    /// grid, which is why `road::layout::prior_roads` refuses to seed from geometry and why both
    /// `Trail Layout` and `GeneratePowerlineLayout` stop without them. Carrying them is what lets a
    /// trace-free run route from a road it built itself.
    ///
    /// Empty for stages that build no route, which is most of them.
    pub(crate) procgen: Vec<(String, Vec<[i32; 2]>)>,
    /// What a stage spawned, for the tier the eight-map diff cannot see. `None` claims nothing;
    /// `Some` is scored against `world.json`'s `spawnTimings` filtered to `folders`.
    ///
    /// The transform is the one `SpawnPrefab` receives — **after** `World.AddPrefab`'s
    /// `Quaternion.Euler(rotation.eulerAngles)` — because that is what the dump records and what
    /// any `TerrainPlacement` frame is built from. See [`crate::oracle::spawndump`].
    pub prefabs: Option<SpawnClaim>,
    /// Every `Serialization.AddPrefab` the stage made, in call order — the `.map`'s prefab section.
    ///
    /// Distinct from `prefabs` above and not derivable from it: that one answers to `spawnTimings`
    /// and holds the rotation *after* `AddPrefab`'s euler round trip, this one answers to
    /// `prefabs.json` and the `.map` and holds the raw rotation's euler angles. See
    /// [`crate::formats::addprefab`], whose `Added::new` is the only place the port spells the conversion.
    ///
    /// A `Vec` rather than an `Option` because a claim is only ever scored in aggregate: the chain
    /// concatenates every stage's and matches per category, so "spawned nothing" and "claimed
    /// nothing" are told apart by the category's total, not by this field.
    pub(crate) added: Vec<crate::formats::addprefab::Added>,
    /// `GenerateErosion`'s delta map when it ran with no capture — see [`super::Handoff::erosion_delta`].
    /// Not a claim: it is never scored and does not count toward [`Self::is_empty`].
    pub(crate) erosion_delta: Option<Vec<f32>>,
}

/// A stage's spawns, plus the folders they must be selected from in the dump.
///
/// The folders come from the stage's own fields rather than from a table here, so a scene edit that
/// repoints a placer cannot silently score it against the old folder's records.
pub struct SpawnClaim {
    pub folders: Vec<String>,
    pub spawned: Vec<crate::formats::spawns::Spawned>,
}

impl StageOut {
    pub fn is_empty(&self) -> bool {
        self.height.is_none()
            && self.biome.is_none()
            && self.topology.is_none()
            && self.splat.is_none()
            && self.water.is_none()
            && self.alpha.is_none()
            && self.placement.is_none()
            && self.paths.is_empty()
            && self.prefabs.is_none()
            && self.added.is_empty()
            // A mesh stage writes no layer and adds no prefab; its chunks ARE its claim, and
            // without this line every one of them reports "the port wrote no layer".
            && self.procedural.is_empty()
    }
}
