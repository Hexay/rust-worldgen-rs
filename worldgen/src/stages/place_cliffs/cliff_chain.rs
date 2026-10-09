//! `PlaceCliffs.Place<ParentSocketType, ChildSocketType>` — the recursive socket chain.
//!
//! A dart that survives every gate in [`crate::stages::place_cliffs`] does not place one cliff. It places a
//! *run* of them: the accepted cliff's male socket is matched to another prefab's female socket,
//! that one's male socket to a third, and so on, and the whole run is scored and kept only if it
//! beats the best run found so far from the same parent. `Process` calls it twice per accepted dart
//! — `PlaceMale` then `PlaceFemale` — and both chains are evaluated *before* the parent is added,
//! so every gate in here reads the maps as they stood before the parent's own TerrainModifiers ran.
//!
//! `parentPrefab.Attribute.Find<ParentSocketType>` is the socket the *child hangs off*, so
//! `PlaceMale` (`Place<DecorSocketFemale, DecorSocketMale>`) attaches to the parent's **female**
//! socket and consumes the child's **male** one. Getting that pairing backwards places a chain that
//! is geometrically plausible and wrong, which is why [`Socket::child`] is spelled out rather than
//! inlined.
//!
//! Five things that are easy to miss, all of them load-bearing:
//!
//! - **The repeat gates run in a different order from the initial ones.** The dart does
//!   filters → anchors → height → checks; the chain does anchors → height → checks → **filters** →
//!   water → environment volumes. A port that reuses the dart's order rejects different candidates.
//! - **The pivot filter is compared against a constant `0.5`, not against a random roll.** The
//!   chain draws no randomness at all except the one `Range` at the top of each call.
//! - **`parentAngle` accumulates `j`, not `k * j`.** The mirrored candidate (`k == -1`) is tried at
//!   `-j` degrees but contributes `+j` to the accumulated angle that terminates the chain at ±160.
//! - **A candidate that scores zero is never committed.** `cliffPlacement.score < num12` is a strict
//!   compare against a freshly zeroed record, so a child landing on its parent's own position —
//!   `Distance2D == 0`, and `num12 * 2 == 0` when it cannot recurse — leaves `prefab` null and the
//!   consumption loop stops before it.
//! - **`break` leaves the scale ladder, not the candidate loop.** The first scale that yields a
//!   placement ends that candidate, and the search moves to the next prefab — so several candidates
//!   can be scored and only the best is kept.
//!
//! The single `SeedRandom.Range(ref seed, 0, prefabs.Length)` at the top of every call is the whole
//! RNG interaction, and the recursion takes the seed by reference, so a chain that recurses one step
//! deeper shifts every later draw in the stage.

mod commit;
mod search;

use commit::commit;
use search::search;

use crate::stagekit::placer::{self, Prefab};
use crate::unity::quat::{self, Quat};
use crate::terrain::sample::Sampler;
use crate::math::seed;
use crate::prefab::spawnfilter::SpawnFilter;
use crate::prefab::terrainanchor::AnchorMode;
use crate::unity::{self, Vec3};

/// Which of the two `DecorSocket*` attributes plays the parent role in this call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Socket {
    Male,
    Female,
}

impl Socket {
    /// The child socket is always the other one — `Place<Female, Male>` and `Place<Male, Female>`
    /// are the only two instantiations.
    pub(crate) fn child(self) -> Socket {
        match self {
            Socket::Male => Socket::Female,
            Socket::Female => Socket::Male,
        }
    }

    fn of(self, prefab: &Prefab) -> Option<Vec3> {
        match self {
            Socket::Male => prefab.socket_male,
            Socket::Female => prefab.socket_female,
        }
    }
}

/// `PlaceCliffs.CliffPlacement`. `prefab` is `None` until a candidate actually beats the incumbent
/// score, and the consumption loop in `Process` stops at the first `None` — see the module header.
#[derive(Clone, Debug)]
pub(crate) struct CliffPlacement {
    pub(crate) count: i32,
    pub(crate) score: i32,
    pub(crate) prefab: Option<usize>,
    pub(crate) pos: Vec3,
    pub(crate) rot: Quat,
    pub(crate) scale: Vec3,
    pub(crate) next: Option<Box<CliffPlacement>>,
}

impl Default for CliffPlacement {
    /// The C# field initialisers: zero, identity, one.
    fn default() -> Self {
        CliffPlacement {
            count: 0,
            score: 0,
            prefab: None,
            pos: Vec3 { x: 0.0, y: 0.0, z: 0.0 },
            rot: quat::IDENTITY,
            scale: Vec3 { x: 1.0, y: 1.0, z: 1.0 },
            next: None,
        }
    }
}

/// The stage fields the repeat half of the walk reads. Separate from
/// [`crate::stages::place_cliffs::Instance`]'s initial half so a caller cannot accidentally pass the dart's
/// anchor mode to the chain.
pub(crate) struct Repeat {
    pub(crate) cutoff_slope: i32,
    pub(crate) min_terrain_height: i32,
    pub(crate) max_terrain_height: i32,
    pub(crate) min_cliff_height: i32,
    pub(crate) max_cliff_height: i32,
    pub(crate) min_cliff_scale: f32,
    pub(crate) max_cliff_scale: f32,
    pub(crate) anchor_mode: AnchorMode,
    pub(crate) filter_mode: i32,
    pub(crate) target_count: i32,
    pub(crate) target_length: i32,
}

/// Everything the gates need that is not per-candidate. Bundled because the recursion threads it
/// through unchanged and a nine-argument recursive call is its own bug.
pub(crate) struct Ctx<'a> {
    pub(crate) sampler: &'a Sampler<'a>,
    pub(crate) filter: &'a SpawnFilter,
    pub(crate) repeat: &'a Repeat,
    pub(crate) world_seed: u32,
    pub(crate) scene: Option<&'a crate::prefab::envvolume::Scene>,
    /// [`search`]'s answers for this dart. A `Ctx` lives for one dart, during which nothing writes
    /// the maps — both chains are computed before the parent is added — so `search` is a pure
    /// function of its key, and the recursion asks the same question from many branches.
    pub(crate) searched: std::cell::RefCell<std::collections::HashMap<SearchKey, Option<(i32, Vec3, Quat, Vec3)>>>,
}

/// Bit patterns, so a hit is an exact repeat: prefab, child socket, anchor, parent rotation, rung.
pub(crate) type SearchKey = (usize, [u32; 3], [u32; 3], [u32; 4], u32);

fn bits3(v: Vec3) -> [u32; 3] {
    [v.x.to_bits(), v.y.to_bits(), v.z.to_bits()]
}

/// `Place<ParentSocketType, ChildSocketType>`.
///
/// `candidates` is `array3` (prefabs carrying a male socket) for `PlaceMale` and `array4` (female)
/// for `PlaceFemale`, as indices into `prefabs`; `parent` indexes `prefabs` too.
#[allow(clippy::too_many_arguments)]
pub(crate) fn place(
    ctx: &Ctx,
    prefabs: &[Prefab],
    candidates: &[usize],
    seed: &mut u32,
    parent: usize,
    parent_pos: Vec3,
    parent_rot: Quat,
    parent_scale: Vec3,
    parent_angle: i32,
    parent_count: i32,
    parent_score: i32,
    parent_socket: Socket,
) -> Option<CliffPlacement> {
    if parent_angle > 160 || parent_angle < -160 {
        return None;
    }
    // The one draw per call, taken before the early-outs below but after the angle test — so a
    // chain that terminates on angle does NOT consume a draw.
    let start = seed::range_i32(seed, 0, candidates.len() as i32) as usize;

    let socket = parent_socket.of(&prefabs[parent]).unwrap_or_else(|| {
        panic!("{}: has no {parent_socket:?} socket to chain from", prefabs[parent].name)
    });
    let anchor = parent_pos + parent_rot.rotate(quat::scale(socket, parent_scale));

    let mut best: Option<CliffPlacement> = None;

    for offset in 0..candidates.len() {
        let index = candidates[(start + offset) % candidates.len()];
        // `prefab == parentPrefab` is reference equality on the loaded array. Ids are unique within
        // a cliff folder — `load_prefabs` would repeat a record only for a duplicated id, and
        // `Process` panics on that below — so the id is the identity.
        if prefabs[index].id == prefabs[parent].id {
            continue;
        }
        let prefab = &prefabs[index];
        let can_recurse = parent_socket.of(prefab).is_some();

        // The satisfied-chain early-out: once the run is both long enough and far enough, stop
        // considering candidates that could extend it further.
        if let Some(best) = &best {
            if best.count > ctx.repeat.target_count
                && best.score > ctx.repeat.target_length
                && can_recurse
            {
                continue;
            }
        }

        let child = parent_socket.child().of(prefab).unwrap_or_else(|| {
            panic!("{}: has no {:?} socket to attach", prefab.name, parent_socket.child())
        });

        let r = ctx.repeat;
        let step = unity::max(
            ((r.max_cliff_scale as f64 - r.min_cliff_scale as f64)
                / crate::stages::place_cliffs::MAX_SCALE_ATTEMPTS as f64) as f32,
            crate::stages::place_cliffs::MIN_SCALE_DELTA,
        );

        let mut ladder = r.max_cliff_scale;
        while ladder >= r.min_cliff_scale {
            let key = (
                index,
                bits3(child),
                bits3(anchor),
                [parent_rot.x.to_bits(), parent_rot.y.to_bits(), parent_rot.z.to_bits(), parent_rot.w.to_bits()],
                ladder.to_bits(),
            );
            let cached = ctx.searched.borrow().get(&key).copied();
            let found = cached.unwrap_or_else(|| {
                let found = search(ctx, prefab, child, anchor, parent_rot, ladder);
                ctx.searched.borrow_mut().insert(key, found);
                found
            });
            match found {
                None => {
                    ladder = placer::narrow(ladder, -step);
                }
                Some((angle, pos, rot, scale)) => {
                    commit(
                        ctx,
                        prefabs,
                        candidates,
                        seed,
                        index,
                        pos,
                        rot,
                        scale,
                        parent_pos,
                        parent_angle + angle,
                        parent_count + 1,
                        parent_score,
                        parent_socket,
                        can_recurse,
                        &mut best,
                    );
                    // Leaves the scale ladder, not the candidate loop.
                    break;
                }
            }
        }
    }
    best
}

/// Walks a finished chain in `World.AddPrefab` order, stopping at the first uncommitted link.
pub(crate) fn links(mut chain: Option<&CliffPlacement>) -> Vec<(usize, Vec3, Quat, Vec3)> {
    let mut out = Vec::new();
    while let Some(link) = chain {
        let Some(prefab) = link.prefab else { break };
        out.push((prefab, link.pos, link.rot, link.scale));
        chain = link.next.as_deref();
    }
    out
}
