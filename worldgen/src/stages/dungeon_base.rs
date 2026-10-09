//! `GenerateDungeonBase` — the underwater lab assembler.
//!
//! Scored segment-by-segment against the probe's `dungeon.json`. A rotation that differs only in
//! the sign of a zero cannot be recorded by that file — see [`score::zero_sign_note`]; such
//! segments still count as misses.
//!
//! [`run`] fails rather than returning an empty [`StageOut`](crate::stagekit::StageOut) when the
//! dump is absent, and fails on a segment mismatch: the map delta alone would pass on nearly any
//! arrangement — see PORT-STATUS §C on vacuous passes.
//!
//! ## What the stage actually does
//!
//! For each `DungeonBaseInfo` on `TerrainMeta.Path.DungeonBaseEntrances`, and each of its
//! `TerrainPathConnect` children whose `Type` matches `ConnectionType`, it grows a graph of
//! socketed prefabs out from the entrance:
//!
//! ```csharp
//! uint seed2 = seed++;
//! List<DungeonSegment> list = new List<DungeonSegment>();
//! DungeonSegment segmentStart = new DungeonSegment();
//! int num = 0;
//! segmentStart.position = item.transform.position;
//! segmentStart.rotation = item.transform.rotation;
//! segmentStart.link = item.GetComponentInChildren<DungeonBaseLink>();
//! for (int j = 0; j < 25; j++)
//! {
//!     List<DungeonSegment> list2 = new List<DungeonSegment> { segmentStart };
//!     PlaceSegments(ref seed2, int.MaxValue, 3, 2, true, false, list2, array2);
//!     int num2 = list2.Count(x => x.link.MaxCountLocal != -1);
//!     if (num2 > num || (num2 == num && list2.Count > list.Count)) { list = list2; num = num2; }
//! }
//! ```
//!
//! then bolts entrances onto the two ends, prunes free-standing zero-cost links, caps every open
//! socket with the End folder, drops transition pieces between mismatched neighbours, and finally
//! `World.AddPrefab("DungeonBase", ...)` for every segment that has a prefab.
//!
//! ## What it mutates, and what a diff can therefore see
//!
//! **Nothing in the world except through `World.AddPrefab`.** No map is written by name. The only
//! observable map delta is what the spawned prefabs' `TerrainModifier`s leave behind (topology
//! bit `1024` only). That constrains where segments landed, not how many or which prefab — the
//! strong check is the segment list, which is why the probe dumps it.
//!
//! ## Four transcription hazards
//!
//! 0. **`Prefab.Load` repeats a prefab `PrefabParameters.Count` times.** The dump records each
//!    asset once with the count beside it; `Shuffle` draws `2 * array.Length`, so the array must
//!    be rebuilt with the duplicates. See [`base_dump::folder`].
//!
//! 1. **Socket identity is component identity.** `IsOccupied` and `SocketMatches` skip a pair whose
//!    two sockets are the *same* `DungeonBaseSocket`. Two segments placed from one prefab share one
//!    `DungeonBaseLink` and therefore one socket list, so the skip fires *between different
//!    segments*. [`base_dump::Socket::id`] is `(link id, index)` for exactly this reason; a per-segment
//!    key would be a different algorithm.
//! 2. **The rotation arrays are shuffled in place and are stage members.** `rotations.Shuffle(ref
//!    seed)` permutes `horizontalRotations`/`verticalRotations`/`pillarRotations` *persistently*,
//!    so their state carries across sockets, prefabs, entrances and calls. `horizontalRotations`
//!    has one element and still draws two randoms per shuffle.
//! 3. **`Matrix4x4.inverse` is an engine intrinsic**, transcribed in [`crate::unity::obb`] from the
//!    documented algorithm rather than read. `Quaternion.FromToRotation` is read from
//!    `UnityPlayer.dll` (icall 2397, `0x1800b6b40`); guesses at it were not bit-exact — read, don't
//!    guess, any further intrinsic.

use crate::prefab::order;
use crate::stagekit::dungeon::base_dump;
use crate::unity::quat::Quat;
use crate::terrain::sample::Sampler;
use crate::unity::Vec3;

mod assemble;
pub(crate) mod bake;
mod place;
mod predicates;
pub(crate) mod score;
mod stage;

#[cfg(test)]
mod tests;

use assemble::assemble;

pub(crate) use stage::run;

const FORWARD: Vec3 = Vec3 { x: 0.0, y: 0.0, z: 1.0 };
const UP: Vec3 = Vec3 { x: 0.0, y: 1.0, z: 0.0 };
const ONE: Vec3 = Vec3 { x: 1.0, y: 1.0, z: 1.0 };
const EXTRUDE_POSITIVE: Vec3 = Vec3 { x: 0.01, y: 0.01, z: 0.01 };
const EXTRUDE_NEGATIVE: Vec3 = Vec3 { x: -0.01, y: -0.01, z: -0.01 };

/// `private const int MaxDepth = 3;` / `MaxFloor = 2;` — the budget and floor caps of the first,
/// unbounded-count `PlaceSegments` call. The named constants and the literals at the call sites
/// disagree in the C# (`4` and `5` are passed for the two entrance calls), so both are spelled at
/// their call site rather than here.
const MAX_DEPTH: i32 = 3;
const MAX_FLOOR: i32 = 2;

#[derive(Clone, Copy, Debug)]
struct Segment {
    position: Vec3,
    rotation: Quat,
    /// Index into [`Assembled::prefabs`]; `None` for the entrance's start segment, which is never
    /// spawned.
    prefab: Option<usize>,
    /// Index into [`Assembled::links`]; `None` for a transition piece.
    link: Option<usize>,
    score: i32,
    cost: i32,
    floor: i32,
    /// The `Quaternion.FromToRotation` call that produced [`Segment::rotation`], carried only so
    /// `MAPX_DUNGEON_FROMTO` can pair the intrinsic's inputs with `dungeon.json`'s answer for the
    /// same segment. Nothing reads it during placement.
    origin: Origin,
}

/// `(from, to)` as `Place` handed them to `Quaternion.FromToRotation`, plus the shuffled rotation
/// the result was pre-multiplied by. Diagnostic only — see [`Segment::origin`].
#[derive(Clone, Copy, Debug)]
struct Origin {
    from: Vec3,
    to: Vec3,
    pre: Quat,
    vertical: bool,
}

impl Default for Origin {
    fn default() -> Origin {
        Origin {
            from: Vec3 { x: 0.0, y: 0.0, z: 0.0 },
            to: Vec3 { x: 0.0, y: 0.0, z: 0.0 },
            pre: crate::unity::quat::IDENTITY,
            vertical: false,
        }
    }
}

/// One candidate in a folder array. `Shuffle` permutes these, so the type is `Copy` and the array
/// is the caller's — permuting a clone would lose the state the next call inherits.
#[derive(Clone, Copy)]
struct Candidate {
    prefab: usize,
    link: usize,
}

#[derive(Clone, Copy)]
struct TransitionCandidate {
    prefab: usize,
    transition: base_dump::Transition,
}

/// The stage's three rotation arrays. Held apart from the read-only world so the in-place shuffle
/// and the `&self` geometry queries do not fight over one borrow.
struct Rotations {
    horizontal: [Quat; 1],
    pillar: [Quat; 4],
    vertical: [Quat; 8],
}

impl Rotations {
    fn new() -> Rotations {
        let y = |degrees: f32| Quat::euler(0.0, degrees, 0.0);
        Rotations {
            horizontal: [y(0.0)],
            pillar: [y(0.0), y(90.0), y(180.0), y(270.0)],
            vertical: [y(0.0), y(45.0), y(90.0), y(135.0), y(180.0), y(225.0), y(270.0), y(315.0)],
        }
    }

    /// `GetRotationList(type).Shuffle(ref seed)`, returning a snapshot of the permuted array. The
    /// permutation is applied to the member array and persists — that is the point.
    fn shuffled(&mut self, kind: base_dump::SocketType, rng: &mut u32) -> Vec<Quat> {
        match kind {
            base_dump::SocketType::Horizontal => {
                order::shuffle(&mut self.horizontal, rng);
                self.horizontal.to_vec()
            }
            base_dump::SocketType::Pillar => {
                order::shuffle(&mut self.pillar, rng);
                self.pillar.to_vec()
            }
            base_dump::SocketType::Vertical => {
                order::shuffle(&mut self.vertical, rng);
                self.vertical.to_vec()
            }
        }
    }
}

/// Everything the placement reads and never writes.
struct World<'a> {
    prefabs: Vec<&'a base_dump::Prefab>,
    /// Every distinct `DungeonBaseLink` component, deduped by instance id. Index equality here *is*
    /// the C#'s reference equality — see hazard 1 in the module docs.
    links: Vec<&'a base_dump::Link>,
    sampler: Sampler<'a>,
}

impl<'a> World<'a> {
    fn link(&self, segment: &Segment) -> Option<&'a base_dump::Link> {
        segment.link.map(|index| self.links[index])
    }
}
