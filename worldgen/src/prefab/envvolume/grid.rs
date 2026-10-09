use crate::unity::Vec3;

use super::Volume;

/// A uniform x/z grid over the volumes' AABBs, so a query tests its neighbourhood and not all 6812.
///
/// **Exact, not approximate.** A cell lists every volume whose AABB touches it, so the candidates
/// are a superset of those a linear scan would reach `aabb_overlaps` with — the ones it omits fail
/// that test by construction. Candidates are visited in ascending volume index, the order the
/// linear scan used, so `Hit` and `Undecided` name the volume they always named; those identities
/// reach error messages, which is why the order is preserved rather than argued away.
///
/// Only `queryable` volumes carrying `bounds` are indexed: `check` skips the rest and
/// `aabb_overlaps` returns false without bounds, so they can never be an answer. At size 1000 that
/// is 404 of 3872.
#[derive(Clone, Debug)]
pub(super) struct Grid {
    pub(super) built_for: usize,
    min_x: f32,
    min_z: f32,
    inv_cell: f32,
    wide: usize,
    tall: usize,
    cells: Vec<Vec<u32>>,
    /// Volumes spanning more than [`OVERSIZED_CELLS`] cells, scanned by every query. Without this
    /// one world-sized volume would be listed in every cell.
    oversized: Vec<u32>,
}

/// Cell edge in metres. Cliff and monument volumes are tens of metres, so this keeps the per-query
/// candidate list to a handful without making the grid itself large.
const CELL: f32 = 64.0;
const OVERSIZED_CELLS: usize = 64;

impl Grid {
    pub(super) fn build(volumes: &[Volume]) -> Grid {
        let indexed: Vec<(u32, Vec3, Vec3)> = volumes
            .iter()
            .enumerate()
            .filter(|(_, v)| v.queryable())
            .filter_map(|(i, v)| {
                v.bounds.map(|(c, e)| (i as u32, c - e, c + e))
            })
            .collect();

        let mut min_x = f32::MAX;
        let mut min_z = f32::MAX;
        let mut max_x = f32::MIN;
        let mut max_z = f32::MIN;
        for (_, lo, hi) in &indexed {
            min_x = min_x.min(lo.x);
            min_z = min_z.min(lo.z);
            max_x = max_x.max(hi.x);
            max_z = max_z.max(hi.z);
        }
        if indexed.is_empty() {
            min_x = 0.0;
            min_z = 0.0;
            max_x = 0.0;
            max_z = 0.0;
        }
        let inv_cell = 1.0 / CELL;
        let wide = (((max_x - min_x) * inv_cell) as usize).saturating_add(1);
        let tall = (((max_z - min_z) * inv_cell) as usize).saturating_add(1);

        let mut grid = Grid {
            built_for: volumes.len(),
            min_x,
            min_z,
            inv_cell,
            wide,
            tall,
            cells: vec![Vec::new(); wide * tall],
            oversized: Vec::new(),
        };
        for (index, lo, hi) in indexed {
            let (x0, x1, z0, z1) = grid.span(lo, hi);
            if (x1 - x0 + 1) * (z1 - z0 + 1) > OVERSIZED_CELLS {
                grid.oversized.push(index);
                continue;
            }
            for z in z0..=z1 {
                for x in x0..=x1 {
                    grid.cells[z * grid.wide + x].push(index);
                }
            }
        }
        grid
    }

    /// The inclusive cell range an AABB touches, clamped to the grid.
    fn span(&self, lo: Vec3, hi: Vec3) -> (usize, usize, usize, usize) {
        let cell = |v: f32, min: f32, limit: usize| {
            let at = ((v - min) * self.inv_cell).floor();
            if at < 0.0 {
                0
            } else {
                (at as usize).min(limit.saturating_sub(1))
            }
        };
        (
            cell(lo.x, self.min_x, self.wide),
            cell(hi.x, self.min_x, self.wide),
            cell(lo.z, self.min_z, self.tall),
            cell(hi.z, self.min_z, self.tall),
        )
    }

    /// Candidate volume indices for a query AABB, ascending and deduplicated.
    pub(super) fn candidates(&self, lo: Vec3, hi: Vec3, out: &mut Vec<u32>) {
        out.clear();
        out.extend_from_slice(&self.oversized);
        let (x0, x1, z0, z1) = self.span(lo, hi);
        for z in z0..=z1 {
            for x in x0..=x1 {
                out.extend_from_slice(&self.cells[z * self.wide + x]);
            }
        }
        out.sort_unstable();
        out.dedup();
    }
}
