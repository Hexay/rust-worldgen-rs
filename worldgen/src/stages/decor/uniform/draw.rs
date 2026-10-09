//! The four draws per site, taken a batch of rows at a time across the pool.
//!
//! Every row visits the same columns and every site spends four draws whatever it decides, so row
//! `r` of a batch starts exactly `4 * columns * r` draws past the batch's seed. Each worker draws
//! whole rows from that jumped seed ([`crate::math::seed::jump`]); the sites and the seed left
//! behind are the serial walk's.

use crate::math::seed::{self, jump::Jump};
use crate::runtime::par::Par;
use crate::stagekit::placer::narrow;
use crate::terrain::sample::{normalize_x, normalize_z};
use crate::terrain::Terrain;

use super::probe::Site;
use super::BATCH;

pub(super) struct Grid {
    /// The column accumulator's values — `num4 += ObjectDistance` from `x0`, the same for every row.
    columns: Vec<f32>,
    row_jump: Jump,
    z1: f32,
    distance: f32,
    dither: f32,
    prefab_count: i32,
    /// The next row's accumulator value.
    row: f32,
    rows: Vec<f32>,
}

impl Grid {
    pub(super) fn new(x: (f32, f32), z: (f32, f32), distance: f32, dither: f32, prefab_count: usize) -> Grid {
        let mut columns = Vec::new();
        let mut column = x.0;
        while column < x.1 {
            columns.push(column);
            column = narrow(column, distance);
        }
        let row_jump = Jump::by(4 * columns.len() as u64);
        Grid { columns, row_jump, z1: z.1, distance, dither, prefab_count: prefab_count as i32, row: z.0, rows: Vec::new() }
    }

    /// Fills `sites` with the next rows — enough to reach [`BATCH`] — and advances `seed` past them.
    /// Leaves `sites` empty once the walk is over.
    pub(super) fn draw_next_batch(&mut self, terrain: &Terrain, par: Par, seed: &mut u32, sites: &mut Vec<Site>) {
        let per_row = self.columns.len();
        self.rows.clear();
        while per_row != 0 && self.row < self.z1 && self.rows.len() * per_row < BATCH {
            self.rows.push(self.row);
            self.row = narrow(self.row, self.distance);
        }
        let starts = self.row_jump.starts_and_advance(seed, self.rows.len());
        sites.resize(self.rows.len() * per_row, Site::default());
        if sites.is_empty() {
            return;
        }
        // A fan-out wakes the whole pool; a small batch is cheaper drawn inline.
        let par = if sites.len() < 2048 { Par::new(1) } else { par };
        let grid = &*self;
        par.map1(sites, per_row, |start, part| {
            for (k, row_sites) in part.chunks_mut(per_row).enumerate() {
                let at = start / per_row + k;
                grid.draw_row(terrain, grid.rows[at], starts[at], row_sites);
            }
        });
    }

    fn draw_row(&self, terrain: &Terrain, row: f32, mut seed: u32, sites: &mut [Site]) {
        let dither = self.dither;
        for (site, &column) in sites.iter_mut().zip(&self.columns) {
            let x = narrow(column, seed::range_f32(&mut seed, -dither, dither));
            let z = narrow(row, seed::range_f32(&mut seed, -dither, dither));
            let (norm_x, norm_z) = (normalize_x(terrain, x), normalize_z(terrain, z));
            let roll = seed::value(&mut seed);
            let index = seed::range_i32(&mut seed, 0, self.prefab_count) as usize;
            *site = Site { x, z, norm_x, norm_z, roll, index };
        }
    }
}

#[cfg(test)]
mod tests;
