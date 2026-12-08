//! The loop's inputs, per-candidate records and outcome.

use crate::unity::gjk::Bounds;
use crate::stagekit::monument::checkplacement::LakeWaterBody;
use crate::stagekit::monument::distanceinfo::Spawn;
use crate::stagekit::monument::score::Settings;
use crate::unity::quat::Quat;
use crate::unity::Vec3;

/// The scene-serialised fields of one `PlaceMonuments` instance. `Attempts` and
/// `IndividualCandidates` are 10000/8 on every instance dumped so far, but they are fields.
#[derive(Clone, Debug)]
pub struct Instance {
    pub(crate) settings: Settings,
    pub(crate) attempts: usize,
    pub(crate) individual_candidates: i32,
    pub(crate) target_count: i32,
    /// `TargetCountWorldSizeMultiplier.Evaluate(World.Size)` — 1.0, or 0.5 below the instance's
    /// threshold. Every curve in the corpus is a step function; see docs/spec/PORT-SPEC.md §6 step 4.
    pub(crate) target_count_multiplier: f32,
}

/// What a prefab contributes to the score and the gates.
#[derive(Clone, Debug)]
pub struct Prefab {
    pub(crate) folder: String,
    pub bounds: Bounds,
    pub tier: i32,
    /// `num4` — `monuments.json`'s `priority`, which the dump has already resolved. See
    /// [`crate::stagekit::monument::score::priority_base`]. Not the key the load order sorts on; see
    /// [`crate::prefab::order::Rank`].
    pub(crate) priority: i32,
    /// `MonumentInfo.MinWorldSize`. Checked per prefab inside the group loop, so a prefab too big
    /// for the map is skipped without spending a single attempt — it does not shorten the array.
    pub(crate) min_world_size: f32,
    pub lake: Option<LakeWaterBody>,
    /// `TerrainAnchor[]`, applied between the score test and `CheckPlacement` — they rewrite `pos.y`.
    pub anchors: Vec<crate::prefab::terrainanchor::TerrainAnchor>,
    /// `TerrainFilter[]`, applied *before* the anchors. See [`crate::prefab::terrain_checks`].
    pub terrain_filters: Vec<crate::prefab::terrain_checks::TerrainFilter>,
    /// `TerrainCheck[]`, applied after `CheckPlacement`.
    pub terrain_checks: Vec<crate::prefab::terrain_checks::TerrainCheck>,
    /// `MonumentInfo.DungeonEntrance`. Adds a third clause to the reject test and snaps the
    /// accepted position onto the dungeon grid — see [`crate::prefab::dungeon`].
    pub dungeon_entrance: Option<crate::prefab::dungeon::DungeonEntrance>,
    /// Whether the prefab carries any rule array this port cannot evaluate yet — `waterChecks`.
    pub(crate) has_unported_rules: bool,
    /// `EnvironmentVolumeCheck[]` — see [`super::gates::environment_volume_checks`].
    pub(crate) environment_volume_checks: Vec<crate::prefab::envvolume::PrefabCheck>,
    /// The `transform.localPosition` of every `TerrainPathConnect` of type `Boat`, in child order.
    /// Empty for every folder but `monument/harbor` and `monument/fishing_village`; see
    /// [`crate::stagekit::monument::boatpath`], which evaluates them.
    pub(crate) boat_connects: Vec<Vec3>,
    /// The prefab's own `EnvironmentVolume` children — the input to the
    /// `CheckEnvironmentVolumes(Underground | TrainTunnels)` term. Empty is the common case and a
    /// constant pass; see [`super::gates::environment_volumes`].
    pub(crate) environment_volumes: Vec<crate::prefab::envvolume::PrefabVolume>,
    /// The `HeightBlendOverlapsTopology` gate (27148878+). `None` where the caller has no
    /// placement bake (the replay harness): the gate then passes, untested.
    pub(crate) height_blend: Option<HeightBlend>,
}

/// `Prefab.HeightBlendOverlapsTopology(pos, rot, scale, mask)`'s inputs: the instance's mask and
/// every height-writing `Monument` placement's blend cells.
#[derive(Clone, Debug)]
pub(crate) struct HeightBlend {
    pub(crate) mask: i32,
    pub(crate) placements: Vec<crate::prefab::terrainplacement::blend::BlendCells>,
}

/// Scene state a gate needs that is not in the eight maps.
///
/// One `Copy` struct rather than another positional parameter on five signatures, and `Option`
/// rather than a default, so a trace that carries no `env_volumes.json` is distinguishable from one
/// whose scene is genuinely empty — the first must count as untested, the second is a real pass.
#[derive(Clone, Copy, Default)]
pub struct World<'a> {
    pub env_volumes: Option<&'a crate::prefab::envvolume::Scene>,
    /// The stage's `ref pathFinder`, for the Boat reachability gate. `None` reads as untested and
    /// over-accepting, the same way `env_volumes` does — a caller with no water map must be
    /// distinguishable from a map with no water. See [`crate::stagekit::monument::boatpath`].
    pub boat: Option<&'a crate::stagekit::monument::boatpath::BoatPath<'a>>,
}

/// One candidate, as the generator leaves it after `ApplyDecorComponents`.
#[derive(Clone, Copy, Debug)]
pub struct Candidate {
    pub pos: Vec3,
    pub rot: Quat,
    pub scale: Vec3,
    /// `vector` in `Process` — the pre-decor position, kept as the dungeon reference point.
    pub(crate) dungeon_pos: Vec3,
}

/// One iteration of the `for k` loop. `Filtered` is a spent attempt that scores nothing — the
/// `factor * factor < num8` `continue`.
#[derive(Clone, Copy, Debug)]
pub enum Attempt {
    Candidate(Candidate),
    Filtered,
}

/// Where the candidate loop gets its attempts.
///
/// Two calls rather than one because the loop breaks on what it *accepts*: a search looks at a
/// batch and then says how much of it the `for k` loop actually ran. Only consumed attempts are
/// draws the game made — the rest stay queued for the next search, whatever its prefab.
pub trait Source {
    /// The next `count` attempts for the prefab at `index`, without spending them. `false` when
    /// there is no such prefab, which ends the run.
    fn peek(&mut self, index: usize, count: usize, into: &mut Vec<Attempt>) -> bool;
    /// Spends the first `count` attempts of the last [`Source::peek`].
    fn consume(&mut self, count: usize);
}

impl<S: Source> Source for &mut S {
    fn peek(&mut self, index: usize, count: usize, into: &mut Vec<Attempt>) -> bool {
        (**self).peek(index, count, into)
    }

    fn consume(&mut self, count: usize) {
        (**self).consume(count)
    }
}

/// How a search runs rather than what it computes: neither field can change a result.
#[derive(Clone, Copy)]
pub struct Exec {
    pub par: crate::runtime::par::Par,
    /// Whether to fill [`Outcome::clock`] — a clock read per candidate, so only under `--profile`.
    pub timed: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Outcome {
    pub placed: Vec<Spawn>,
    /// The `prefabs` slot each entry of `placed` came from, same length and order. `Spawn` carries
    /// the folder but not which prefab in it, and `World.AddPrefab` needs the id — so a caller that
    /// has to name what was placed reads it here rather than guessing from the folder.
    pub(crate) slots: Vec<usize>,
    /// Candidates that passed the score test but reached a gate with no data to evaluate it.
    pub gates_skipped: usize,
    /// Candidates that reached the boat-reachability gate with no water map to evaluate it — see
    /// [`super::gates::boat_path`]. Same reading as `gates_skipped`: non-zero means this stage is
    /// untested at that gate.
    pub boat_checks_skipped: usize,
    /// Candidates that reached `CheckEnvironmentVolumes` with nothing to evaluate it against — see
    /// [`super::gates::environment_volumes`].
    pub environment_volumes_skipped: usize,
    /// Per-candidate scores, in evaluation order — the stream `MAPX_MONUMENT_SCORE` records.
    ///
    /// Empty unless [`Self::record_scores`] is set. See it for why.
    pub scores: Vec<Scored>,
    /// Where the candidates die, counted at each short-circuit of the `||` chain.
    pub(crate) funnel: Funnel,
    /// Whether to collect [`Self::scores`] at all.
    ///
    /// Only `worldgen-lab replay` reads them: it diffs them against the recorded stream, which is
    /// the strongest oracle this stage has. A chained run has no recording to diff against, and one
    /// instance evaluates millions of candidates. Off by default so a new caller has to ask.
    pub(crate) record_scores: bool,
    pub(crate) clock: super::clock::Clock,
}

/// The candidate funnel, each field counting arrivals at that gate rather than survivors of it.
///
/// Same instrument as the decor and cliff placers print, and for the same reason: the gate chain is
/// a short circuit, so only arrival counts say which term is actually being paid for. `scored`
/// minus `beat_best` is the work that computed a score nobody used.
#[derive(Clone, Copy, Debug, Default)]
pub struct Funnel {
    /// Iterations of the `for k` loop, and how many of them the filter roll spent.
    pub(crate) attempts: u64,
    pub(crate) filtered: u64,
    pub(crate) candidates: u64,
    /// Survived `distanceinfo::Reject` — i.e. actually walked the GJK distances.
    pub(crate) measured: u64,
    pub(crate) scored: u64,
    pub(crate) beat_best: u64,
    pub(crate) past_filters: u64,
    pub(crate) past_anchors: u64,
    pub(crate) past_placement: u64,
    pub(crate) accepted: u64,
}

#[derive(Clone, Copy, Debug)]
pub struct Scored {
    /// Which prefab in the arranged array scored this — the join key against the recorded stream,
    /// and the only direct evidence that the port's load order matches the game's.
    pub prefab: usize,
    /// The candidate position **before** `ApplyTerrainAnchors`, which is what the probe records:
    /// it is injected at the `num9 <= num7` gate, and the anchors run inside the same `||` chain
    /// after it. Storing the anchored position here instead would make `y` incomparable, and `y`
    /// feeds the OBB that every distance in this record comes from.
    pub pos: Vec3,
    /// Kept so a distance disagreement can be reduced to the OBB pair that produced it — the
    /// stream records the distances but not the boxes, and one ulp is only diagnosable per pair.
    pub rot: Quat,
    pub scale: Vec3,
    pub min_same_type: f32,
    pub min_different_type: f32,
    pub score: i32,
    pub best: i32,
    pub accepted: bool,
}
