//! The runs the embankments are raised along: lifted stretches (`AddRuns`) and floating ones
//! (`AddFills`), each a fresh `PathList` over a slice of the rail's nodes.

use super::{floor_to_int, get_point, side, wrap_index, Env, RailLift, CLEARANCE, TUNNEL};
use crate::stagekit::path::{PathInterpolator, PathList};
use crate::stagekit::terrain_carve::{self, HeightMap};
use crate::stages::rail::terrain::adjust_terrain_fade;
use crate::terrain::sample::{index, normalize_x, normalize_z};
use crate::unity::{ceil_to_int, lerp, max, min, slerp, v2};

/// Height-map cell bounds, inclusive.
pub(super) struct Region {
    pub(super) min_x: i32,
    pub(super) min_z: i32,
    pub(super) max_x: i32,
    pub(super) max_z: i32,
}

/// `RaiseEmbankments` — every run inside the caller's one `Push`, so each reads the same `src`.
pub(super) fn raise_embankments(env: &Env, map: &mut HeightMap, runs: &[PathList]) {
    let cells = (env.input.topology.as_slice(), map.terrain.splat_res);
    for run in runs {
        terrain_carve::raise_terrain_height(
            map,
            env.par,
            run,
            &|_, _| 1.0,
            &|xn, zn| lerp(0.125, 0.25, adjust_terrain_fade(cells, xn, zn)),
            env.noise,
            slerp::Model::default(),
        );
    }
}

pub(super) fn add_runs(lift: &RailLift, runs: &mut Vec<PathList>) {
    let circular = lift.rail.path.circular;
    let count = lift.rail.path.points.len() as i32;
    let n = if circular { count - 1 } else { count };
    let lifted = |k: i32| lift.lift[k as usize] > 0.0;
    let mut first = 0;
    if circular {
        while first < n && lifted(first) {
            first += 1;
        }
        if first == n {
            first = 0;
        }
    }
    let mut list: Vec<i32> = Vec::new();
    for j in 0..=n {
        let k = (first + j) % n;
        if j < n && lifted(k) {
            if list.is_empty() && (circular || k > 0) {
                list.push((k - 1 + n) % n);
            }
            list.push(k);
        } else if !list.is_empty() {
            if circular || k > *list.last().unwrap() {
                list.push(k);
            }
            if list.len() >= 2 {
                runs.push(create_run(&lift.rail, &list));
            }
            list.clear();
        }
    }
}

pub(super) fn add_fills(env: &Env, map: &HeightMap, lift: &mut RailLift, fills: &mut Vec<PathList>) {
    let rail = &lift.rail;
    let path = &rail.path;
    let half_width = rail.width * 0.5;
    let inner = half_width - rail.inner_padding;
    let step = path.length / (path.points.len() - 1) as f32;
    let (mut open, mut first, mut last) = (false, 0, 0);
    // Spans are collected, then filled: `AddFill` mutates the lift this loop reads, but nothing
    // the loop reads.
    let mut spans = Vec::new();
    let mut next = 0.0f32;
    while next <= path.length {
        let distance = next;
        next += 1.0;
        let point = get_point(rail, distance);
        if (env.topology(point) & TUNNEL) != 0 {
            continue;
        }
        let along = side(rail, distance);
        let edge = min(env.height(map, point - along * half_width), env.height(map, point + along * half_width));
        let bed = min(env.height(map, point - along * inner), env.height(map, point + along * inner));
        if point.y as f64 - min(edge, bed) as f64 <= CLEARANCE as f64 {
            continue;
        }
        let at = distance / step;
        let (from, to) = (floor_to_int(at) - 1, ceil_to_int(at) + 1);
        if open && from <= last + 1 {
            last = last.max(to);
            continue;
        }
        if open {
            spans.push((first, last));
        }
        open = true;
        first = from;
        last = to;
    }
    if open {
        spans.push((first, last));
    }
    for (first, last) in spans {
        add_fill(env, lift, first, last, fills);
    }
}

fn add_fill(env: &Env, lift: &mut RailLift, first: i32, last: i32, fills: &mut Vec<PathList>) {
    let mut list = Vec::new();
    for i in first..=last {
        if let Some(k) = wrap_index(lift, i) {
            if (env.topology(lift.rail.path.points[k]) & TUNNEL) != 0 {
                add_fill_run(lift, &mut list, fills);
            } else {
                list.push(k as i32);
            }
        }
    }
    add_fill_run(lift, &mut list, fills);
}

fn add_fill_run(lift: &mut RailLift, indices: &mut Vec<i32>, fills: &mut Vec<PathList>) {
    if indices.len() >= 2 {
        fills.push(create_run(&lift.rail, indices));
        lift.filled = true;
    }
    indices.clear();
}

/// `CreateRun` — `new PathList(name, points)` leaves every field the copy does not name at its
/// default.
fn create_run(rail: &PathList, indices: &[i32]) -> PathList {
    let points = indices.iter().map(|&i| rail.path.points[i as usize]).collect();
    let mut run = PathList {
        name: rail.name.clone(),
        path: PathInterpolator::new(points),
        spline: rail.spline,
        start: false,
        end: false,
        width: rail.width,
        inner_padding: rail.inner_padding,
        outer_padding: rail.outer_padding,
        inner_fade: rail.inner_fade,
        outer_fade: rail.outer_fade,
        random_scale: rail.random_scale,
        mesh_offset: 0.0,
        terrain_offset: rail.terrain_offset,
        splat: 0,
        topology: 0,
        hierarchy: 0,
    };
    run.path.recalculate_tangents();
    run
}

pub(super) fn create_region(map: &HeightMap, run: &PathList) -> Region {
    let terrain = map.terrain;
    let reach = (run.width as f64 + run.outer_padding as f64 + run.outer_fade as f64 * 0.25) as f32;
    let (mut low, mut high) = (v2(f32::MAX, f32::MAX), v2(f32::MIN, f32::MIN));
    for point in &run.path.points {
        low = v2(min(low.x, point.x - reach), min(low.y, point.z - reach));
        high = v2(max(high.x, point.x + reach), max(high.y, point.z + reach));
    }
    let res = map.res;
    Region {
        min_x: index(normalize_x(terrain, low.x), res),
        min_z: index(normalize_z(terrain, low.y), res),
        max_x: index(normalize_x(terrain, high.x), res),
        max_z: index(normalize_z(terrain, high.y), res),
    }
}
