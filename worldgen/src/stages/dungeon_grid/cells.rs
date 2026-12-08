//! Phase 2 (entrances become stations), phase 4b (the cell fill) and phase 5 (the descent). The
//! grids themselves are [`super::lattice`]; phase 3 is [`super::paths`].

use crate::stagekit::pathfinder::{point, Point};
use crate::prefab::order;
use crate::unity::quat::IDENTITY;
use crate::unity::{v3, Vec3};

use crate::stagekit::dungeon::grid_dump::{self, Connection, Prefab};
use super::blockers::Blockers;
use super::geometry;
use super::lattice::Lattice;
use crate::stagekit::dungeon::runfile;
use super::Node;

/// Phase 2. Returns one `(entrance, station prefab, cell)` triple per placed station, in order — the
/// caller turns those into `PathLink`s.
pub(crate) fn place_stations(
    lattice: &mut Lattice,
    blockers: &Blockers,
    entrances: &[runfile::Entrance],
    connection_type: &str,
    stations: &mut [usize],
    monuments: &[Vec3],
    seed: &mut u32,
) -> Vec<(usize, usize, (i32, i32))> {
    let mut placed = Vec::new();
    for (entrance_index, entrance) in entrances.iter().enumerate() {
        for (kind, connect) in &entrance.path_connects {
            if kind != connection_type {
                continue;
            }
            let (cx, cy) = lattice.grid.world_to_grid(*connect);
            if !lattice.finder.is_walkable(point(cx, cy)) {
                continue;
            }
            let Some(node) = lattice.finder.find_closest_walkable(point(cx, cy), 1) else {
                continue;
            };
            let station_point = lattice.finder.nodes[node].point;

            let Some(chosen) =
                pick_station(lattice, blockers, entrance, *connect, (cx, cy), stations, seed)
            else {
                continue;
            };

            lattice.set_cell(cx, cy, chosen);
            lattice.finder.set_cost(point(cx, cy), i32::MAX);

            // Captured by the `AddNode` closure *before* the four calls and read by every one of
            // them: the first station of a run seeds `secondaryNodeList`, later ones seed
            // `unconnectedNodeList`.
            let is_start_point = lattice.secondary.is_empty();
            lattice.secondary.retain(|&n| lattice.nodes[n].point != station_point);
            lattice.unconnected.retain(|&n| lattice.nodes[n].point != station_point);

            let cell = lattice.prefabs[chosen].cell.clone().expect("a station carries a grid cell");
            for (connection, x, y) in [
                (cell.west, cx - 1, cy),
                (cell.east, cx + 1, cy),
                (cell.south, cx, cy - 1),
                (cell.north, cx, cy + 1),
            ] {
                if connection == Connection::None {
                    continue;
                }
                add_node(lattice, x, y, station_point, entrance, monuments, is_start_point);
            }
            placed.push((entrance_index, chosen, (cx, cy)));
        }
    }
    placed
}

fn add_node(
    lattice: &mut Lattice,
    x: i32,
    y: i32,
    station: Point,
    entrance: &runfile::Entrance,
    monuments: &[Vec3],
    is_start_point: bool,
) {
    let Some(index) = lattice.finder.find_closest_walkable(point(x, y), 1) else { return };
    let at = lattice.finder.nodes[index].point;
    lattice.nodes.push(Node { point: at, monument: find_closest(monuments, entrance.position) });
    let node = lattice.nodes.len() - 1;
    if is_start_point {
        lattice.secondary.push(node);
    } else {
        lattice.unconnected.push(node);
    }
    lattice.connect(at, station);
}

/// `TerrainPath.FindClosest(Monuments, pos)` — `SqrMagnitude2D` (since 27148878; `Distance2D`
/// before), with `!(d >= best)`, so the **first** of several equidistant monuments wins and an
/// empty list yields `null`.
pub(crate) fn find_closest(monuments: &[Vec3], at: Vec3) -> Option<usize> {
    let mut chosen = None;
    let mut best = f32::MAX;
    for (index, monument) in monuments.iter().enumerate() {
        let distance = (*monument - at).sqr_magnitude_2d();
        if !(distance >= best) {
            chosen = Some(index);
            best = distance;
        }
    }
    chosen
}

/// The station selection: shuffle, then rank lexicographically — fewest open sides facing a dead
/// end first, then distance, keeping the **last** of any distance tie because the guard is
/// `num4 <= num2 && (num4 != num2 || !(num < num3))`. With no blockers every survivor has the same
/// dead-end count, so this is the pre-27148878 rule.
fn pick_station(
    lattice: &Lattice,
    blockers: &Blockers,
    entrance: &runfile::Entrance,
    connect: Vec3,
    at: (i32, i32),
    stations: &mut [usize],
    seed: &mut u32,
) -> Option<usize> {
    let (cx, cy) = at;
    let max = lattice.count() - 1;
    let (west, east) = (lattice.neighbour(cx - 1, cy), lattice.neighbour(cx + 1, cy));
    let (south, north) = (lattice.neighbour(cx, cy - 1), lattice.neighbour(cx, cy + 1));
    let side = |p: Option<&Prefab>, pick: fn(&grid_dump::Cell) -> Connection| {
        p.and_then(|p| p.cell.as_ref()).map_or(Connection::None, pick)
    };
    let want = [
        (west.is_some() || cx <= 0, side(west, |c| c.east)),
        (east.is_some() || cx >= max, side(east, |c| c.west)),
        (south.is_some() || cy <= 0, side(south, |c| c.north)),
        (north.is_some() || cy >= max, side(north, |c| c.south)),
    ];
    let dead_end = [
        blockers.is_dead_end(lattice, cx - 1, cy),
        blockers.is_dead_end(lattice, cx + 1, cy),
        blockers.is_dead_end(lattice, cx, cy - 1),
        blockers.is_dead_end(lattice, cx, cy + 1),
    ];

    let cell_world = lattice.grid.grid_to_world(cx, cy);
    let entrance_bounds = geometry::volume_bounds(&entrance.volume, entrance.position, IDENTITY);

    order::shuffle(stations, seed);
    let mut chosen = None;
    let mut best = f32::MAX;
    let mut best_dead_ends = i32::MAX;
    for &candidate in stations.iter() {
        let prefab = &lattice.prefabs[candidate];
        let Some(cell) = prefab.cell.as_ref() else { continue };
        let mine = [cell.west, cell.east, cell.south, cell.north];
        if want.iter().zip(mine).any(|(&(test, theirs), ours)| test && ours != theirs) {
            continue;
        }
        let Some(volume) = prefab.volume.as_ref() else { continue };
        if geometry::intersects_2d(
            &geometry::volume_bounds(volume, cell_world, IDENTITY),
            &entrance_bounds,
        ) {
            continue;
        }
        let Some(link) = prefab.link_child.as_ref() else { continue };
        let distance = (connect - (cell_world + link.up.local_position)).magnitude_2d();
        let dead_ends = dead_end
            .iter()
            .zip(mine)
            .filter(|&(&dead, side)| dead && side != Connection::None)
            .count() as i32;
        if dead_ends <= best_dead_ends && (dead_ends != best_dead_ends || !(best < distance)) {
            chosen = Some(candidate);
            best = distance;
            best_dead_ends = dead_ends;
        }
    }
    chosen
}

/// Phase 4b — fill every hashed cell that is not a station.
///
/// Two things here are not the obvious reading. The winner is the **last** acceptable candidate, not
/// the first: the assignment happens inside the loop and only a candidate whose west and south
/// variants also agree ends the scan. And where the hash says a side is open but the neighbour cell
/// is still empty, the test is that this side's connection is non-`None`, not that it matches
/// anything.
pub(crate) fn fill_cells(lattice: &mut Lattice, tunnels: &mut [usize], seed: &mut u32) {
    let count = lattice.count();
    for m in 0..count {
        for n in 0..count {
            if !lattice.finder.is_walkable(point(m, n)) {
                continue;
            }
            let hash = lattice.hash_at(point(m, n));
            if hash.value() == 0 {
                continue;
            }
            order::shuffle(tunnels, seed);
            for &candidate in tunnels.iter() {
                let Some(cell) = lattice.prefabs[candidate].cell.clone() else { continue };
                let west = lattice.neighbour(m - 1, n).cloned();
                let east = lattice.neighbour(m + 1, n).cloned();
                let south = lattice.neighbour(m, n - 1).cloned();
                let north = lattice.neighbour(m, n + 1).cloned();
                let sides: [(Connection, &Option<Prefab>, fn(&grid_dump::Cell) -> Connection, bool); 4] = [
                    (cell.west, &west, |c| c.east, hash.west),
                    (cell.east, &east, |c| c.west, hash.east),
                    (cell.south, &south, |c| c.north, hash.south),
                    (cell.north, &north, |c| c.south, hash.north),
                ];
                let matches = sides.iter().all(|&(mine, theirs, pick, open)| match theirs {
                    Some(p) => p.cell.as_ref().is_some_and(|c| mine == pick(c)),
                    None if open => mine != Connection::None,
                    None => mine == Connection::None,
                });
                if !matches {
                    continue;
                }
                let avoided = sides.iter().any(|&(mine, theirs, _, _)| match theirs {
                    Some(p) => mine != Connection::None && cell.should_avoid(p.id),
                    None => false,
                });
                if avoided {
                    continue;
                }
                lattice.set_cell(m, n, candidate);
                let variant = |theirs: &Option<Prefab>, mine, pick: fn(&grid_dump::Cell) -> _| {
                    theirs.as_ref().and_then(|p| p.cell.as_ref()).is_none_or(|c| mine == pick(c))
                };
                if variant(&west, cell.west_variant, |c| c.east_variant)
                    && variant(&south, cell.south_variant, |c| c.north_variant)
                {
                    break;
                }
            }
        }
    }
}

/// Phase 5 — one y offset for the whole lattice, dropped 3 m at a time until every occupied cell
/// passes, and the sweep repeated until a whole pass moves nothing.
pub(crate) fn descend(
    lattice: &Lattice,
    mut valid: impl FnMut(&Prefab, Vec3) -> Result<bool, String>,
) -> Result<Vec3, String> {
    let mut offset = v3(0.0, 0.0, 0.0);
    loop {
        let previous = offset;
        for m in 0..lattice.count() {
            for n in 0..lattice.count() {
                let Some(prefab) = lattice.cell(m, n) else { continue };
                let world = lattice.grid.grid_to_world(m, n);
                while !valid(prefab, offset + world)? {
                    offset.y -= 3.0;
                }
            }
        }
        // `Vector3 !=` is a squared-distance epsilon, not a bitwise compare.
        if (offset - previous).sqr_magnitude() < 9.999_999_4e-11 {
            return Ok(offset);
        }
    }
}
