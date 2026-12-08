//! Reading the terrain maps the way the game reads them.
//!
//! `TerrainHeightMap`/`TerrainTopologyMap`/`TerrainBiomeMap` are what every placement and layout
//! stage queries, so these five methods are shared infrastructure rather than river-specific.
//!
//! `DeepSeaManager` is deliberately absent: its bounds are centred at x = -5900 with a 4000 m
//! extent, which cannot overlap a world of size 6000 or less (max |x| = 3000). Every sampler here
//! would otherwise need the deep-sea branch.

use std::cell::RefCell;

use crate::unity::slerp;
use crate::terrain::Terrain;

mod coords;
mod fade;
mod height;
mod maps;
mod raster;
mod topology;

pub(crate) use coords::{
    coordinate, denormalize, denormalize_x, denormalize_y, denormalize_z, height01_norm, index,
    normalize_x, normalize_y, normalize_z,
};
pub(crate) use fade::{get_topology_fade, has_topology};
pub(crate) use raster::{for_each_quad, for_each_triangle};

pub struct Sampler<'a> {
    pub terrain: &'a Terrain,
    pub(crate) height: &'a [i16],
    pub(crate) topology: &'a [i32],
    pub(crate) biome: &'a [u8],
    pub(crate) splat: &'a [u8],
    /// `TerrainPlacementMap`. `None` reads as unblocked everywhere, which is what the game does
    /// before the rail and road stages set it.
    pub(crate) placement: Option<&'a [bool]>,
    pub slerp: slerp::Model,
    /// Whether GetNormal is modelled as Mono double-widened IL (true) or plain f32.
    pub(crate) wide_normals: bool,
    /// Answers already computed by [`Sampler::get_topology_radius_norm_until`], this run.
    ///
    /// **Sound by borrow, not by discipline.** This struct holds `topology` as a shared reference,
    /// so no `&mut` to the map can exist while the memo does and no entry can go stale — the
    /// placers already drop their sampler before `spawn_prefab` writes. That is the whole safety
    /// argument, and it is why the cache lives here rather than in a `thread_local`, where a
    /// topology write anywhere would silently poison it.
    ///
    /// The `RefCell` is also what makes `Sampler` `!Sync`, which is deliberate: a sampler shared
    /// across workers would be sharing this cache too. Build one per worker — it is eight
    /// references and costs nothing. See `stages::cliff_topology`.
    pub(crate) disc: RefCell<Vec<(DiscKey, i32)>>,
}

/// Every input the disc walk reads, so equal keys mean an identical walk over identical cells.
///
/// The radius is in the key as well as the bounds it produced: `disc_reach` compares a squared
/// distance in *cells* against a radius in *metres*, so two radii can agree on the bounding box and
/// still carve different rows out of it. `stop` is in the key because an early exit returns a
/// *prefix* of the OR, which is only interchangeable with another prefix taken under the same mask.
type DiscKey = (i32, i32, i32, i32, i32, i32, u32, i32);

/// Small on purpose, and searched most-recent-first.
///
/// The win is a run of identical queries — the orientation search measures 2.9 to 5.9 distinct
/// discs per 112 calls — so a hit is almost always the newest entry. The cap is what bounds the
/// cost for the callers with NO reuse: `GenerateErosionSplat`'s serial accumulate asks once per
/// cell and would otherwise pay a growing scan to learn nothing. Eight tuples is a couple of cache
/// lines against a disc walk of hundreds of cells.
const DISC_MEMO_CAP: usize = 8;

/// `BitUtility.Short2Float`. Not `1.0 / 32767.0` — the game hard-codes this constant and it is not
/// the exact reciprocal, so a "tidier" spelling shifts every height in the map.
pub(crate) const SHORT_2_FLOAT: f32 = 3.051944E-05;

/// `BitUtility.Byte2Float`.
fn byte2float(b: i32) -> f32 {
    b as f32 * 0.003921569
}

/// A [`Sampler`]'s map references without its memo, which makes it `Sync`: a fan-out captures
/// this and each worker builds its own sampler from it.
#[derive(Clone, Copy)]
pub(crate) struct Maps<'a> {
    terrain: &'a Terrain,
    height: &'a [i16],
    topology: &'a [i32],
    biome: &'a [u8],
    splat: &'a [u8],
    placement: Option<&'a [bool]>,
    slerp: slerp::Model,
    wide_normals: bool,
}

impl<'a> Maps<'a> {
    pub(crate) fn sampler(&self) -> Sampler<'a> {
        Sampler {
            terrain: self.terrain,
            height: self.height,
            topology: self.topology,
            biome: self.biome,
            splat: self.splat,
            placement: self.placement,
            slerp: self.slerp,
            wide_normals: self.wide_normals,
            disc: Default::default(),
        }
    }
}

impl<'a> Sampler<'a> {
    pub(crate) fn maps(&self) -> Maps<'a> {
        Maps {
            terrain: self.terrain,
            height: self.height,
            topology: self.topology,
            biome: self.biome,
            splat: self.splat,
            placement: self.placement,
            slerp: self.slerp,
            wide_normals: self.wide_normals,
        }
    }

    pub fn normalize_x(&self, x: f32) -> f32 {
        normalize_x(self.terrain, x)
    }

    pub fn normalize_z(&self, z: f32) -> f32 {
        normalize_z(self.terrain, z)
    }

    fn height_res(&self) -> i32 {
        self.terrain.height_res
    }

    fn side_res(&self) -> i32 {
        self.terrain.splat_res
    }
}

/// The largest `dx >= 0` whose cell still passes `GetTopologyRadius`'s
/// `!((dx*dx + dz2) as f32 > limit)`, or `-1` when the row lies entirely outside the disc.
///
/// `dx*dx + dz2` is an exact integer and `as f32` is monotone, so the predicate is monotone
/// non-decreasing in `|dx|` and a row's passing cells are exactly `|dx| <= reach`. That makes the
/// bound a rewrite of the inner loop rather than an approximation of it — the `sqrt` is only a
/// starting point, and both `while`s re-test with the original comparison.
///
/// Worth the trouble because `PlaceCliffsUniform` evaluates this predicate about a billion times:
/// a 15 m `CheckTopologyRadius` is a 31x31 box on every `ApplyTerrainFilters` call.
fn disc_reach(dz2: i32, limit: f32) -> i32 {
    let passes = |dx: i32| !(((dx * dx + dz2) as f32) > limit);
    if !passes(0) {
        return -1;
    }
    let mut reach = (limit - dz2 as f32).max(0.0).sqrt() as i32;
    while passes(reach + 1) {
        reach += 1;
    }
    while !passes(reach) {
        reach -= 1;
    }
    reach
}

#[cfg(test)]
mod tests;
