//! The serial half of `PlaceCliffsUniform.Process`: the grid, the draws, the sort and the placement.
//! [`Walk::visit`] with no cache is the reference walk; [`super::speculate`] feeds it entries
//! computed ahead.

use crate::math::seed;
use crate::prefab::order::{self, Rank};
use crate::prefab::terrainfootprint::CellRect;
use crate::stagekit::placer::{self, narrow, Placed};
use crate::terrain::context::Context;
use crate::terrain::sample;

use super::search::{self, Entry, Searcher, Site};
use super::Output;

/// `for (num3 = 128; num3 > 0; num3 /= 2)` around the row and column walks, as an iterator over
/// grid points so sites can be drawn ahead across row and resolution boundaries.
pub(super) struct Grid {
    x0: f32,
    x1: f32,
    z0: f32,
    z1: f32,
    distance: f32,
    step: i32,
    stride: f32,
    row: f32,
    column: f32,
}

impl Grid {
    pub(super) fn new(context: &Context, distance: f32) -> Grid {
        let (x0, z0) = (context.terrain.position.x, context.terrain.position.z);
        let step = 128;
        Grid {
            x0,
            x1: narrow(x0, context.terrain.extent.x),
            z0,
            z1: narrow(z0, context.terrain.extent.z),
            distance,
            step,
            stride: stride(distance, step),
            row: z0,
            column: x0,
        }
    }
}

fn stride(distance: f32, step: i32) -> f32 {
    (distance as f64 * step as f64) as f32
}

impl Iterator for Grid {
    type Item = (f32, f32);

    fn next(&mut self) -> Option<(f32, f32)> {
        while self.step > 0 {
            if self.row < self.z1 {
                if self.column < self.x1 {
                    let column = self.column;
                    self.column = narrow(column, self.stride);
                    return Some((column, self.row));
                }
                self.row = narrow(self.row, self.stride);
                self.column = self.x0;
                continue;
            }
            self.step /= 2;
            self.stride = stride(self.distance, self.step);
            self.row = self.z0;
            self.column = self.x0;
        }
        None
    }
}

/// The site's three stage draws. They read no map, which is what lets them run ahead of the walk.
pub(super) fn draw(context: &Context, seed: &mut u32, dither: f32, (column, row): (f32, f32)) -> Site {
    let x = narrow(column, seed::range_f32(seed, -dither, dither));
    let z = narrow(row, seed::range_f32(seed, -dither, dither));
    let (norm_x, norm_z) = (sample::normalize_x(&context.terrain, x), sample::normalize_z(&context.terrain, z));
    let roll = seed::value(seed);
    Site { x, z, norm_x, norm_z, roll }
}

/// Entries computed ahead for one site, and what the walk did with them.
pub(super) struct Cached<'s> {
    pub(super) entries: &'s mut Vec<(usize, Entry)>,
    /// Every rectangle filled since the entries were computed.
    pub(super) filled: &'s [CellRect],
}

/// Everything a placement changes, plus the output.
pub(super) struct Walk<'a> {
    pub(super) searcher: &'a Searcher<'a>,
    /// `array` in the C#, permuted in place by the sort.
    pub(super) order: Vec<usize>,
    spawned: Vec<i32>,
    ranks_dirty: bool,
    hints: Vec<[usize; 2]>,
    pub(super) out: Output,
}

impl<'a> Walk<'a> {
    pub(super) fn new(searcher: &'a Searcher<'a>, seed: u32) -> Walk<'a> {
        let n = searcher.prefabs.len();
        Walk {
            searcher,
            order: (0..n).collect(),
            spawned: vec![0; n],
            ranks_dirty: true,
            hints: vec![[0; 2]; n],
            out: Output::new(seed),
        }
    }

    /// One site, in walk order. Returns the filled rectangle when a placement raised ground.
    pub(super) fn visit(&mut self, context: &mut Context, site: &Site, mut cached: Option<Cached>) -> Option<CellRect> {
        let searcher = self.searcher;
        self.out.counters.sites += 1;
        if self.ranks_dirty {
            let (prefabs, spawned) = (searcher.prefabs, &self.spawned);
            order::bubble_sort(&mut self.order, |&i| Rank { priority: prefabs[i].priority, spawned_count: spawned[i] });
            self.ranks_dirty = false;
        } else {
            self.out.sorts_skipped += 1;
        }

        let winner = {
            let sampler = searcher.sampler(context);
            if !searcher.pivot_passes(&sampler, site) {
                if let Some(cached) = cached {
                    self.out.speculation.wasted += cached.entries.len() as u64;
                }
                return None;
            }
            self.out.speculation.past_pivot += 1;
            let mut winner = None;
            for &index in &self.order {
                let taken = cached.as_mut().map(|c| take(c, index));
                let entry = match taken {
                    Some(Taken::Fresh(entry)) => entry,
                    other => {
                        match other {
                            Some(Taken::Stale) => self.out.speculation.stale += 1,
                            Some(Taken::Missing) => self.out.speculation.missing += 1,
                            _ => {}
                        }
                        searcher.search(&sampler, index, site, &mut self.hints[index])
                    }
                };
                search::count(&mut self.out.counters, searcher.turns.len(), &entry);
                // A failed footprint check does NOT break: the walk falls through to the next prefab
                // in sorted order — the one control-flow difference from every other placer.
                if let Some(best) = entry.best.filter(|&best| searcher.footprint_passes(context, index, best)) {
                    winner = Some((index, best));
                    break;
                }
            }
            if let Some(cached) = cached {
                self.out.speculation.wasted += cached.entries.len() as u64;
            }
            winner
        };

        let (index, (pos, rot, scale)) = winner?;
        self.spawned[index] += 1;
        self.ranks_dirty = true;
        self.out.counters.placed += 1;
        self.out.placed.push(Placed { prefab: index, pos, rot, scale });
        // The fill lands after the search's sampler is dropped and ahead of the prefab's own
        // modifiers: `FillTerrainFootprint` returns before `World.AddPrefab` runs `SpawnPrefab`.
        let filled = searcher.footprint(index).and_then(|footprint| {
            let round = crate::unity::quat::add_prefab_euler_round_trip(rot);
            footprint.fill(&context.terrain, &mut context.height, pos, round, scale)
        });
        placer::spawn_prefab(context, &searcher.prefabs[index].modifiers, pos, rot, scale);
        filled
    }
}

enum Taken {
    Fresh(Entry),
    /// A fill since the entry was computed reached a cell it read.
    Stale,
    Missing,
}

/// Removes `index`'s entry from the cache and says whether it still holds.
fn take(cached: &mut Cached, index: usize) -> Taken {
    let Some(at) = cached.entries.iter().position(|(i, _)| *i == index) else { return Taken::Missing };
    let (_, entry) = cached.entries.swap_remove(at);
    if cached.filled.iter().any(|rect| rect.overlaps(&entry.read)) {
        Taken::Stale
    } else {
        Taken::Fresh(entry)
    }
}
