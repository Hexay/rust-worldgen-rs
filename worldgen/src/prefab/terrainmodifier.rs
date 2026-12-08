//! `TerrainModifier` — the radial stamp a spawned prefab writes into height, splat and topology.
//!
//! `World.SpawnPrefab` calls `ApplyTerrainPlacements` then `ApplyTerrainModifiers` on every prefab
//! it spawns, and for the object placers the modifiers are the whole of it: measured at size 4500,
//! every topology stamp those stages leave is a disc whose bits are only ever set, which is
//! `TerrainTopologyAdd` and not a texture-backed `TerrainPlacement`. See CAPTURE-GAPS §6.
//!
//! Two details decide whether a transcription is exact:
//!
//! - **`src` is `dst`.** `TerrainMap<T>` allocates one array and points both at it; they diverge
//!   only between an explicit `Push()` and `Pop()`, and nothing on the spawn path calls either. So
//!   `SetHeight`'s `GetSrcHeight01` and `AddHeight`'s `GetDstHeight01` read the same cell the write
//!   goes to, and a second modifier on the same cell sees the first one's result.
//! - **Every scalar in `ApplyFilter` is a `float` local**, so each rounds once — but `(float)res *
//!   (num - num2)` is a subtract *and* a multiply under one store, and spelling that in f32 rounds
//!   twice. See docs/guides/BIT-EXACT-METHOD.md on the four narrowing points.
//!
//! Two entry points: [`apply`] (topology only, for `PlaceMonuments`) and [`apply_all`] (all seven
//! subclasses over a [`Maps`] of every writable layer). Spellings that look interchangeable:
//!
//! - `scale.y * Radius` and `OneOverSize.x * radius` are widened, though a *single* f32 multiply
//!   evaluated in f64 and narrowed once is the identical f32 — BIT-EXACT §6's corollary. The
//!   widened form reads the same as the two-operation cases beside it, which genuinely need it.
//! - The `ApplyFilter` bounds use the wide `sample::index`. A narrow `TerrainMap.Index` equals the
//!   C# only for a power-of-two `res`: the topology map is one, the height map (`size/2 + 1`) is not.

use crate::unity::quat::{self, Quat};
use crate::terrain::sample::{index, normalize_y};
use crate::terrain::Terrain;
use crate::unity::Vec3;

/// `TerrainTopology.RIVER`, the only `topologyNot` any modifier passes.
const RIVER: i32 = 16384;

/// `TerrainHeightSet.Mode`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HeightMode {
    Set,
    Raise,
    Lower,
}

/// The seven concrete `TerrainModifier` subclasses, with the one field each adds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Kind {
    TopologyAdd(i32),
    TopologySet(i32),
    /// `TerrainHeightAdd.Delta`, in metres — scaled by `TerrainMeta.OneOverSize.y` at apply time.
    HeightAdd(f32),
    HeightRaise,
    HeightSet(HeightMode),
    SplatSet(i32),
    SplatRemove(i32),
    /// `TerrainCarve` — `AlphaMap.SetAlpha(position, 0f, opacity, radius, fade)`, and nothing else.
    /// The only modifier that writes the alpha map, which is why [`Maps::alpha`] is optional.
    Carve,
    /// `TerrainPlacementBlocked` — the only modifier that writes the placement map, and the only
    /// one that ignores `Opacity` entirely. Every rock-formation and coastal-rock prefab the decor
    /// placers spawn carries one, which is why the layer had to become writable here.
    PlacementBlocked,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Modifier {
    pub(crate) kind: Kind,
    pub(crate) opacity: f32,
    pub(crate) radius: f32,
    pub(crate) fade: f32,
    /// The attribute's own transform relative to the prefab root, which
    /// `TerrainModifierEx.ApplyTerrainModifiers` scales, rotates and offsets by the spawn.
    pub(crate) world_position: Vec3,
}

/// The maps a modifier may write. Height and splat resolutions differ, so they are not one grid.
pub(crate) struct Maps<'a> {
    pub(crate) terrain: &'a Terrain,
    pub(crate) height: &'a mut Vec<i16>,
    pub(crate) topology: &'a mut Vec<i32>,
    pub(crate) splat: &'a mut Vec<u8>,
    /// Read-only, and only by `RemoveSplat`, which picks the channel it donates to from the biome.
    pub(crate) biome: &'a [u8],
    /// Only `TerrainCarve` writes it, and only `PlaceMonuments` places a prefab that carries one
    /// (`powerplant_1`, `trainyard_1`, `water_treatment_plant_1`, `radtown_small_3`, all in
    /// `monument/large` and `monument/small`). `None` for a caller that does not claim the layer,
    /// which then refuses the modifier rather than dropping its write.
    pub(crate) alpha: Option<&'a mut Vec<u8>>,
    /// Only `TerrainPlacementBlocked` writes it. `None` means *not allocated*, not "unclaimed":
    /// `TerrainMeta.PlacementMap` comes into existence part-way through a run and the C# guard is
    /// `if ((bool)TerrainMeta.PlacementMap)` on the map itself, so an absent map is a modifier that
    /// legitimately does nothing — unlike [`Self::alpha`], where absent means the trace was captured
    /// without `MAPX_SNAPSHOT_FULL` and skipping would lose a real write.
    pub(crate) placement: Option<&'a mut Vec<bool>>,
}

/// `TerrainModifierEx.ApplyTerrainModifiers(modifiers, pos, rot, scale)`.
///
/// `Vector3.Scale` then `rot * vector` then the add: all three are `Vector3` operators writing
/// float fields, so each component rounds at each step. Only `scale.y` reaches `Apply`.
pub(crate) fn apply_all(maps: &mut Maps, modifiers: &[Modifier], pos: Vec3, rot: Quat, scale: Vec3) {
    for modifier in modifiers {
        let world = pos + rot.rotate(quat::scale(modifier.world_position, scale));
        apply_one(maps, modifier, world, scale.y);
    }
}

/// The topology-only entry point, for a caller that holds no height or splat map.
///
/// `PlaceMonuments` reaches the modifiers this way: its own `Maps` owns its buffers, and the
/// placement half beside it has already claimed the other layers. A non-topology modifier here is
/// a write that would be silently lost, so it is a panic rather than a skip — [`read`] accepts all
/// seven kinds now that the object placers need them, and this is where the narrower caller says
/// so. Unreachable today: every prefab in the monument corpus carrying one also carries a
/// `TerrainPlacement`, which `monument_terrain` refuses first.
#[cfg(test)]
pub(crate) fn apply(
    modifiers: &[Modifier],
    terrain: &Terrain,
    res: i32,
    topology: &mut [i32],
    pos: Vec3,
    rot: Quat,
    scale: Vec3,
) {
    for modifier in modifiers {
        let at = pos + rot.rotate(quat::scale(modifier.world_position, scale));
        let radius = (scale.y as f64 * modifier.radius as f64) as f32;
        let fade = (scale.y as f64 * modifier.fade as f64) as f32;
        let norm_x = crate::terrain::sample::normalize_x(terrain, at.x);
        let norm_z = crate::terrain::sample::normalize_z(terrain, at.z);

        let (mask, set) = match modifier.kind {
            Kind::TopologyAdd(mask) => (mask, false),
            Kind::TopologySet(mask) => (mask, true),
            other => panic!("{other:?} needs a height or splat map; this caller has only topology"),
        };
        stamp_topology(terrain, res, topology, norm_x, norm_z, radius, fade, mask, set);
    }
}

/// `TerrainModifier.Apply(pos, scale)` — the radius and fade scale with the spawn, the opacity
/// does not.
fn apply_one(maps: &mut Maps, modifier: &Modifier, pos: Vec3, scale: f32) {
    let opacity = modifier.opacity;
    let radius = (scale as f64 * modifier.radius as f64) as f32;
    let fade = (scale as f64 * modifier.fade as f64) as f32;

    let norm_x = crate::terrain::sample::normalize_x(maps.terrain, pos.x);
    let norm_z = crate::terrain::sample::normalize_z(maps.terrain, pos.z);

    match modifier.kind {
        Kind::TopologyAdd(mask) => topology(maps, norm_x, norm_z, radius, fade, mask, false),
        Kind::TopologySet(mask) => topology(maps, norm_x, norm_z, radius, fade, mask, true),
        Kind::HeightAdd(delta) => {
            // `opacity * Delta * TerrainMeta.OneOverSize.y` is the argument to a float parameter,
            // so the two multiplies evaluate wide and narrow once at the call.
            let one_over_y = 1.0f32 / maps.terrain.extent.y;
            let d = (opacity as f64 * delta as f64 * one_over_y as f64) as f32;
            height(maps, norm_x, norm_z, 0.0, d, radius, fade, HeightOp::Add, 0);
        }
        Kind::HeightRaise => {
            let h = normalize_y(maps.terrain, pos.y);
            height(maps, norm_x, norm_z, h, opacity, radius, fade, HeightOp::Raise, 0);
        }
        Kind::HeightSet(mode) => {
            let h = normalize_y(maps.terrain, pos.y);
            let op = match mode {
                HeightMode::Set => HeightOp::Set,
                HeightMode::Raise => HeightOp::Raise,
                HeightMode::Lower => HeightOp::Lower,
            };
            // 27148878: `TerrainHeightSet.Apply` fades away from RIVER unless it raises below the ocean.
            let underwater_raise = mode == HeightMode::Raise && pos.y < crate::terrain::waterlevel::OCEAN_LEVEL;
            let topology_not = if underwater_raise { 0 } else { RIVER };
            height(maps, norm_x, norm_z, h, opacity, radius, fade, op, topology_not);
        }
        Kind::SplatSet(id) => splat_set(maps, norm_x, norm_z, id, opacity, radius, fade),
        Kind::SplatRemove(id) => {
            // The Cliffside gate is on the modifier, not on the map: a cell inside a cliff keeps
            // its splat. `GetTopology(position, mask)` is the single-cell read, not the radius one.
            let res = maps.terrain.splat_res;
            let x = index(norm_x, res);
            let z = index(norm_z, res);
            if maps.topology[(z * res + x) as usize] & (1 << 23) != 0 {
                return;
            }
            splat_remove(maps, norm_x, norm_z, id, opacity, radius, fade);
        }
        Kind::Carve => carve(maps, norm_x, norm_z, opacity, radius, fade),
        Kind::PlacementBlocked => placement_blocked(maps, norm_x, norm_z, radius, fade),
    }
}

mod stamp;
use stamp::{apply_filter, carve, height, placement_blocked, topology, HeightOp};
#[cfg(test)]
use stamp::stamp_topology;

/// Per-cell record of every height modifier write, for the blame table.
///
/// A sink rather than a field on [`Maps`], which is built at a dozen call sites that have no
/// interest in it. Off unless [`set_enabled`](trace::set_enabled) — see `pipeline::install_process_sinks`;
/// [`take`](trace::take) drains it.
pub(crate) mod trace;

pub(crate) mod splat;
use splat::{splat_remove, splat_set};

mod read;
pub(crate) use read::{read, read_for};

#[cfg(test)]
mod tests;
