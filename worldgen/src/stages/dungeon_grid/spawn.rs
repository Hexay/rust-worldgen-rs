//! Phase 8 — every `World.AddPrefab("Dungeon", ..)` the stage makes, in the order it makes them.
//!
//! Order is part of the answer: `prefabs.json` is a list, not a set, and `WorldSerialization` writes
//! it in insertion order. Links first, then the cells, then the transition pieces.

use crate::prefab::order;
use crate::unity::quat::{Quat, IDENTITY};
use crate::unity::{v3, Vec3};

use super::lattice::Lattice;
use crate::stagekit::dungeon::grid_dump::{self, Prefab};
use super::{Link, ONE};

#[derive(Clone, Copy, Debug)]
pub(crate) struct Spawn {
    /// Index into the prefab table.
    pub(crate) prefab: usize,
    pub(crate) position: Vec3,
    pub(crate) rotation: Quat,
    pub(crate) scale: Vec3,
}

/// The three spawn loops, in order.
pub(crate) fn collect(
    lattice: &Lattice,
    chains: &[Link],
    offset: Vec3,
    transitions: &mut [usize],
    seed: &mut u32,
) -> Vec<Spawn> {
    let mut spawns = Vec::new();

    // The link segments carry their own pose; `offset` was folded into the upwards origin before
    // the chains were grown, so it must not be applied again here.
    for chain in chains {
        for side in [&chain.downwards, &chain.upwards] {
            for segment in &side.segments {
                let Some(prefab) = segment.prefab else { continue };
                spawns.push(Spawn {
                    prefab,
                    position: segment.position,
                    rotation: segment.rotation,
                    scale: segment.scale,
                });
            }
        }
    }

    let count = lattice.count();
    for m in 0..count {
        for n in 0..count {
            let Some(prefab) = lattice.cell_index(m, n) else { continue };
            spawns.push(Spawn {
                prefab,
                position: offset + lattice.grid.grid_to_world(m, n),
                rotation: IDENTITY,
                scale: ONE,
            });
        }
    }

    for m in 0..count - 1 {
        for n in 0..count - 1 {
            let here = lattice.cell(m, n).and_then(|p| p.cell.clone());
            let east = lattice.cell(m + 1, n).and_then(|p| p.cell.clone());
            let north = lattice.cell(m, n + 1).and_then(|p| p.cell.clone());

            if let (Some(a), Some(b)) = (&here, &east) {
                if a.east_variant != b.west_variant {
                    let offset_x = v3(lattice.grid.cell_size_half, 0.0, 0.0);
                    let matches = |t: &grid_dump::Cell| {
                        t.west == a.east
                            && t.east == b.west
                            && t.west_variant == a.east_variant
                            && t.east_variant == b.west_variant
                    };
                    push_transition(
                        lattice, transitions, seed, matches, offset,
                        lattice.grid.grid_to_world(m, n) + offset_x, &mut spawns,
                    );
                }
            }

            // The C#'s guard here is on `prefab20` and `prefab22` only — the east neighbour is not
            // re-tested, so a cell with no east neighbour still gets its north transition.
            let (Some(a), Some(c)) = (&here, &north) else { continue };
            if a.north_variant == c.south_variant {
                continue;
            }
            let offset_z = v3(0.0, 0.0, lattice.grid.cell_size_half);
            let matches = |t: &grid_dump::Cell| {
                t.south == a.north
                    && t.north == c.south
                    && t.south_variant == a.north_variant
                    && t.north_variant == c.south_variant
            };
            push_transition(
                lattice, transitions, seed, matches, offset,
                lattice.grid.grid_to_world(m, n) + offset_z, &mut spawns,
            );
        }
    }

    spawns
}

/// `array4.Shuffle(ref seed)` then the first match wins — the shuffle happens whether or not any
/// candidate matches, so it must not be skipped when the loop finds nothing.
#[allow(clippy::too_many_arguments)]
fn push_transition(
    lattice: &Lattice,
    transitions: &mut [usize],
    seed: &mut u32,
    matches: impl Fn(&grid_dump::Cell) -> bool,
    offset: Vec3,
    at: Vec3,
    spawns: &mut Vec<Spawn>,
) {
    order::shuffle(transitions, seed);
    for &candidate in transitions.iter() {
        let Some(cell) = lattice.prefabs[candidate].cell.as_ref() else { continue };
        if matches(cell) {
            spawns.push(Spawn {
                prefab: candidate,
                position: offset + at,
                rotation: IDENTITY,
                scale: ONE,
            });
            return;
        }
    }
}

/// The prefab a spawn names, for the scorer's message.
pub(crate) fn name(prefabs: &[Prefab], spawn: &Spawn) -> String {
    prefabs[spawn.prefab].name.rsplit('/').next().unwrap_or_default().to_string()
}
