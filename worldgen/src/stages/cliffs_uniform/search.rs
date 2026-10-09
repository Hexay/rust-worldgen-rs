//! One prefab's 112-turn orientation search at one site — a pure function of the maps it reads, so
//! [`super::speculate`] can run it ahead of the walk and reuse it until a fill touches its read box.

use crate::prefab::terrain_checks;
use crate::prefab::terrainanchor::{self, AnchorMode};
use crate::prefab::terrainfootprint::{self, CellRect, Footprint};
use crate::stagekit::placer::{self, Counters, Prefab};
use crate::terrain::context::Context;
use crate::terrain::sample::{self, Sampler};
use crate::unity::quat::Quat;
use crate::unity::{slerp, v3, Vec3};

use super::Instance;

/// One site's three draws, taken in the game's order before anything reads a map.
#[derive(Clone, Copy)]
pub(super) struct Site {
    pub(super) x: f32,
    pub(super) z: f32,
    pub(super) norm_x: f32,
    pub(super) norm_z: f32,
    pub(super) roll: f32,
}

/// What one prefab's search found, and the funnel it walked to find it.
#[derive(Clone, Copy)]
pub(super) struct Entry {
    pub(super) best: Option<(Vec3, Quat, Vec3)>,
    pub(super) anchors: u32,
    pub(super) checks: u32,
    /// Every height cell the search can have read — see [`Searcher::read_box`].
    pub(super) read: CellRect,
}

/// The stage's fixed inputs, shared read-only by every worker.
pub(super) struct Searcher<'a> {
    pub(super) slerp: slerp::Model,
    pub(super) wide_normals: bool,
    pub(super) instance: &'a Instance,
    pub(super) prefabs: &'a [Prefab],
    pub(super) footprints: &'a [Option<Footprint>],
    pub(super) turns: Vec<(Quat, Option<usize>)>,
    pub(super) world_seed: u32,
    /// Per prefab, the farthest unscaled anchor/check offset and the largest anchor radius.
    pub(super) reach: Vec<(f32, f32)>,
}

impl<'a> Searcher<'a> {
    pub(super) fn sampler<'c>(&self, context: &'c Context) -> Sampler<'c> {
        context.sampler(self.slerp, self.wide_normals)
    }

    pub(super) fn footprint(&self, index: usize) -> Option<&'a Footprint> {
        self.footprints.get(index).and_then(Option::as_ref)
    }

    pub(super) fn pivot_passes(&self, sampler: &Sampler, site: &Site) -> bool {
        if self.instance.filter_mode & placer::PIVOT_POINT == 0 {
            return true;
        }
        let factor = self.instance.filter.factor(sampler, site.norm_x, site.norm_z, true, 0.0);
        !placer::pivot_rejects(factor, site.roll)
    }

    /// Build 288's footprint gate against the round-tripped rotation; see `walk::Walk::visit`.
    pub(super) fn footprint_passes(&self, context: &Context, index: usize, best: (Vec3, Quat, Vec3)) -> bool {
        let Some(footprint) = self.footprint(index) else { return true };
        let (at, candidate, scale) = best;
        let round = crate::unity::quat::add_prefab_euler_round_trip(candidate);
        let map = terrainfootprint::HeightMap { terrain: &context.terrain, height: &context.height };
        footprint.check(&map, at, round, scale)
    }

    /// The per-prefab body of `PlaceCliffsUniform.Process`. `hint` is only where the anchor walk
    /// starts — see `terrainanchor::maximize_height_from` — so any hint gives the same entry.
    pub(super) fn search(&self, sampler: &Sampler, index: usize, site: &Site, hint: &mut [usize; 2]) -> Entry {
        let instance = self.instance;
        let prefab = &self.prefabs[index];
        let height = sampler.get_height_norm(site.norm_x, site.norm_z);
        let mut pos = v3(site.x, height, site.z);
        let mut rot = prefab.local_rotation;
        let mut scale = prefab.local_scale;
        let mut trace = crate::prefab::decor_component::no_trace();
        crate::prefab::decor_component::apply(
            &prefab.decor, sampler, self.world_seed, &mut pos, &mut rot, &mut scale, &mut trace,
        );

        let mut best: Option<(Vec3, Quat, Vec3)> = None;
        let (mut anchors, mut checks) = (0u32, 0u32);
        // How far each turn got: 0 filters, 1 anchors, 2 checks, 3 through. A twin is credited its
        // original's funnel instead of re-running it.
        let mut reached = [0u8; 112];
        let anchor_filter =
            (instance.filter_mode & placer::TERRAIN_ANCHOR_POINTS != 0).then_some(&instance.filter);
        let check_filter =
            (instance.filter_mode & placer::TERRAIN_CHECK_POINTS != 0).then_some(&instance.filter);
        for (t, &(turn, twin)) in self.turns.iter().enumerate() {
            if let Some(first) = twin {
                anchors += u32::from(reached[first] >= 1);
                checks += u32::from(reached[first] >= 2);
                continue;
            }
            let candidate = rot.mul(turn);
            let mut at = pos;
            if !terrain_checks::apply_terrain_filters(&prefab.terrain_filters, sampler, at, candidate, scale, None) {
                continue;
            }
            reached[t] = 1;
            anchors += 1;
            let anchored = match anchor_filter {
                None if instance.anchor_mode == AnchorMode::MaximizeHeight => terrainanchor::maximize_height_from(
                    &prefab.terrain_anchors, sampler, &mut at, candidate, scale, hint,
                ),
                _ => terrainanchor::apply_mode(
                    &prefab.terrain_anchors, sampler, anchor_filter, instance.anchor_mode, &mut at, candidate, scale,
                ),
            };
            if !anchored {
                continue;
            }
            reached[t] = 2;
            checks += 1;
            if !terrain_checks::apply_terrain_checks(&prefab.terrain_checks, sampler, at, candidate, scale, check_filter) {
                continue;
            }
            // ApplyWaterChecks and ApplyEnvironmentVolumeChecks are empty on every prefab these two
            // folders load — see `has_unported_rules`, which stops the run otherwise.
            if best.is_none_or(|(held, _, _)| held.y < at.y) {
                best = Some((at, candidate, scale));
            }
        }
        Entry { best, anchors, checks, read: self.read_box(sampler, index, site, scale) }
    }

    /// A conservative box of the height cells the search reads: the bilinear site height and the
    /// `DecorAlign` normal at the site, and every anchor's and check's bilinear sample and radius
    /// walk. Offsets are bounded by `|scale|max * |offset|` since a turn preserves length; filters
    /// read no height. Only sound while the decor leaves `pos.xz` alone — see `safety`.
    fn read_box(&self, sampler: &Sampler, index: usize, site: &Site, scale: Vec3) -> CellRect {
        let (offset, radius) = self.reach[index];
        let largest = scale.x.abs().max(scale.y.abs()).max(scale.z.abs());
        // A metre of slack for the rounding in the rotation and the arm's own f32 sums.
        let reach = (largest as f64 * offset as f64 + radius as f64 + 1.0) as f32;
        let terrain = sampler.terrain;
        let res = terrain.height_res as f64;
        // The bilinear sampler scales by `res - 1` and `TerrainMap.Index` by `res`; two cells of
        // margin cover the normal's one-sided neighbours.
        let low = |norm: f32| (norm as f64 * (res - 1.0)).floor() as i32 - 2;
        let high = |norm: f32| (norm as f64 * res).ceil() as i32 + 2;
        CellRect {
            min_x: low(sample::normalize_x(terrain, site.x - reach)),
            max_x: high(sample::normalize_x(terrain, site.x + reach)),
            min_z: low(sample::normalize_z(terrain, site.z - reach)),
            max_z: high(sample::normalize_z(terrain, site.z + reach)),
        }
    }
}

/// [`Searcher::reach`] for one prefab.
pub(super) fn reach(prefab: &Prefab) -> (f32, f32) {
    let anchors = prefab.terrain_anchors.iter().map(|a| a.world_position.magnitude());
    let checks = prefab.terrain_checks.iter().map(|c| c.world_position.magnitude());
    let offset = anchors.chain(checks).fold(0.0f32, f32::max);
    let radius = prefab.terrain_anchors.iter().map(|a| a.radius).fold(0.0f32, f32::max);
    (offset, radius)
}

/// Adds one prefab's search to the probe's call counters.
pub(super) fn count(counters: &mut Counters, turns: usize, entry: &Entry) {
    counters.apply_decor += 1;
    counters.apply_terrain_filters += turns as u64;
    counters.apply_terrain_anchors += u64::from(entry.anchors);
    counters.apply_terrain_checks += u64::from(entry.checks);
}
