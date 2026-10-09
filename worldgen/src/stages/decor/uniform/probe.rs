//! The pure half of a site, probed ahead of the serial walk in [`super::place`].
//!
//! Pivot, decor, terrain filters, anchors and checks read only the maps, and the prefab is fixed by
//! the site's own draw, so a row's sites can be probed in parallel against the current maps. The
//! walk re-probes the rest of the row after every placement, so no probe outlives the maps it read.
//! Environment-volume checks, `IsValidLocation` and the footprint stay serial, in the walk.

use crate::terrain::context::Context;
use crate::prefab::terrain_checks;
use crate::runtime::par::Par;
use crate::stagekit::placer::{self, Prefab};
use crate::unity::quat::Quat;
use crate::terrain::sample::Sampler;
use crate::unity::slerp;
use crate::prefab::terrainanchor;
use crate::unity::{v3, Vec3};

use super::Instance;

/// One site's four draws, taken in the game's order before anything reads a map — see `draw`.
#[derive(Clone, Copy, Default)]
pub(super) struct Site {
    pub(crate) x: f32,
    pub(crate) z: f32,
    pub(crate) norm_x: f32,
    pub(crate) norm_z: f32,
    pub(crate) roll: f32,
    pub(crate) index: usize,
}

/// How far a site got through the pure gates — each variant is also the funnel it reached.
pub(super) enum Probe {
    Pivot,
    Filters,
    Anchors,
    Checks,
    Passed(Vec3, Quat, Vec3),
}

pub(super) struct Probing<'a> {
    pub(crate) context: &'a Context,
    pub(crate) slerp: slerp::Model,
    pub(crate) wide_normals: bool,
    pub(crate) instance: &'a Instance,
    pub(crate) prefabs: &'a [Prefab],
    pub(crate) world_seed: u32,
}

impl Probing<'_> {
    fn sampler(&self) -> Sampler<'_> {
        self.context.sampler(self.slerp, self.wide_normals)
    }

    /// Two fan-outs, so the heavy half is balanced over the pivot passers — see
    /// `cliffs_uniform::search`.
    pub(crate) fn probe(&self, par: Par, sites: &[Site]) -> Vec<Probe> {
        // A fan-out wakes the whole pool; below these sizes the work is cheaper than the wake.
        let pivot_par = if sites.len() < 2048 { Par::new(1) } else { par };
        let mut probes: Vec<Probe> = (0..sites.len()).map(|_| Probe::Pivot).collect();
        let mut passes = vec![false; sites.len()];
        pivot_par.map1(&mut passes, 1, |start, part| {
            let sampler = self.sampler();
            for (k, pass) in part.iter_mut().enumerate() {
                *pass = self.pivot(&sampler, &sites[start + k]);
            }
        });
        let passers: Vec<usize> = (0..sites.len()).filter(|&i| passes[i]).collect();
        let gates_par = if passers.len() < 16 { Par::new(1) } else { par };
        let mut found: Vec<Probe> = (0..passers.len()).map(|_| Probe::Pivot).collect();
        gates_par.map1(&mut found, 1, |start, part| {
            let sampler = self.sampler();
            for (k, slot) in part.iter_mut().enumerate() {
                *slot = self.gates(&sampler, &sites[passers[start + k]]);
            }
        });
        for (at, probe) in passers.into_iter().zip(found) {
            probes[at] = probe;
        }
        probes
    }

    fn pivot(&self, sampler: &Sampler, site: &Site) -> bool {
        if self.instance.filter_mode & placer::PIVOT_POINT == 0 {
            return true;
        }
        let factor = self.instance.filter.factor(sampler, site.norm_x, site.norm_z, true, 0.0);
        !placer::pivot_rejects(factor, site.roll)
    }

    fn gates(&self, sampler: &Sampler, site: &Site) -> Probe {
        let instance = self.instance;
        let prefab = &self.prefabs[site.index];
        let height = sampler.get_height_norm(site.norm_x, site.norm_z);
        let mut pos = v3(site.x, height, site.z);
        let mut rot = prefab.local_rotation;
        let mut scale = prefab.local_scale;
        let mut trace = crate::prefab::decor_component::no_trace();
        crate::prefab::decor_component::apply(&prefab.decor, sampler, self.world_seed, &mut pos, &mut rot, &mut scale, &mut trace);

        // No global filter on this one: `PlaceDecorUniform` calls the four-argument overload.
        if !terrain_checks::apply_terrain_filters(&prefab.terrain_filters, sampler, pos, rot, scale, None) {
            return Probe::Filters;
        }
        let anchor_filter =
            (instance.filter_mode & placer::TERRAIN_ANCHOR_POINTS != 0).then_some(&instance.filter);
        if !terrainanchor::apply_mode(
            &prefab.terrain_anchors, sampler, anchor_filter, instance.anchor_mode, &mut pos, rot, scale,
        ) {
            return Probe::Anchors;
        }
        let check_filter =
            (instance.filter_mode & placer::TERRAIN_CHECK_POINTS != 0).then_some(&instance.filter);
        if !terrain_checks::apply_terrain_checks(&prefab.terrain_checks, sampler, pos, rot, scale, check_filter) {
            return Probe::Checks;
        }
        Probe::Passed(pos, rot, scale)
    }
}
