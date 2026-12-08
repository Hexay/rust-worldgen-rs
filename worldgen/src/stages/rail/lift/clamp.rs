//! `ClampToBeds` / `ClampToSlopes`: after an embankment raise, pull each raised cell back down to
//! what the nearby track beds allow. Both read `src` (pre-raise) and `dst` (raised) inside the
//! caller's `Push`, and only ever lower `dst` toward `src`.

use super::runs::Region;
use super::{Env, RailLift, SLEEPER_ZONE, TUNNEL};
use crate::math::mathx::short2float;
use crate::stagekit::path::PathList;
use crate::stagekit::terrain_carve::HeightMap;
use crate::terrain::sample::{coordinate, denormalize_x, denormalize_z, normalize_y};
use crate::unity::{inverse_lerp, lerp, max, min, smooth_step, sqrt, v3, Vec3};

const CAP_FADE: f32 = 2.0;
const FILL_SLOPE: f32 = 1.0;
const FILL_MARGIN: f32 = 0.5;

type Sample = [f32; 4];

/// `CollectBeds` — per lift with any sample near the region, its index and those samples.
fn collect_beds(map: &HeightMap, region: &Region, lifts: &[RailLift]) -> Vec<(usize, Vec<Sample>)> {
    let (terrain, res) = (map.terrain, map.res);
    let lo_x = denormalize_x(terrain, coordinate(region.min_x, res)) as f64;
    let lo_z = denormalize_z(terrain, coordinate(region.min_z, res)) as f64;
    let hi_x = denormalize_x(terrain, coordinate(region.max_x, res)) as f64;
    let hi_z = denormalize_z(terrain, coordinate(region.max_z, res)) as f64;
    let mut beds = Vec::new();
    for (k, lift) in lifts.iter().enumerate() {
        let r = clamp_reach(&lift.rail) as f64;
        let near: Vec<Sample> = lift
            .samples
            .iter()
            .filter(|s| {
                let (x, z) = (s[0] as f64, s[2] as f64);
                !(x < lo_x - r) && !(x > hi_x + r) && !(z < lo_z - r) && !(z > hi_z + r)
            })
            .copied()
            .collect();
        if !near.is_empty() {
            beds.push((k, near));
        }
    }
    beds
}

/// The cells of `region` the raise lifted (`dst > src`), with their index, `src`, `dst` and
/// world position.
fn raised_cells(map: &HeightMap, region: &Region) -> Vec<(usize, f32, f32, Vec3)> {
    let (terrain, res) = (map.terrain, map.res);
    let mut cells = Vec::new();
    for i in region.min_z..=region.max_z {
        for j in region.min_x..=region.max_x {
            let at = (i * res + j) as usize;
            let height = short2float(map.height()[at]);
            let current = short2float(map.dst()[at]);
            if current <= height {
                continue;
            }
            let position = v3(
                denormalize_x(terrain, coordinate(j, res)),
                0.0,
                denormalize_z(terrain, coordinate(i, res)),
            );
            cells.push((at, height, current, position));
        }
    }
    cells
}

pub(super) fn clamp_to_beds(map: &mut HeightMap, region: &Region, lifts: &[RailLift]) {
    let terrain = map.terrain;
    let beds = collect_beds(map, region, lifts);
    // Each cell reads only its own `src`/`dst`, so listing them up front changes no value.
    for (at, height, current, position) in raised_cells(map, region) {
        let (mut weights, mut lifted) = (0.0f32, 0.0f32);
        let (mut nearest_distance, mut bed, mut t) = (f32::MAX, f32::MAX, 0.0f32);
        for (k, samples) in &beds {
            let rail = &lifts[*k].rail;
            let reach = clamp_reach(rail);
            let Some((nearest, distance)) = try_get_nearest(samples, position, reach) else {
                continue;
            };
            let gap = (max(distance - SLEEPER_ZONE, 0.0) as f64 + 0.01f32 as f64) as f32;
            let falloff = 1.0 - smooth_step(0.0, 1.0, inverse_lerp(SLEEPER_ZONE, reach, distance)) as f64;
            let weight = (falloff / (gap as f64 * gap as f64)) as f32;
            weights += weight;
            lifted = (lifted as f64 + weight as f64 * nearest[3] as f64) as f32;
            if !(distance >= nearest_distance) {
                nearest_distance = distance;
                bed = bed_height(rail, nearest[1], distance);
                let radius = bed_radius(rail);
                t = 1.0 - smooth_step(0.0, 1.0, inverse_lerp(radius, radius + CAP_FADE, distance));
            }
        }
        if !(weights <= 0.0) {
            let a = (terrain.position.y as f64
                + height as f64 * terrain.extent.y as f64
                + lifted as f64 / weights as f64) as f32;
            let y = lerp(a, min(a, bed), t);
            let clamped = max(height, min(current, normalize_y(terrain, y)));
            if clamped < current {
                map.set_dst(at, clamped);
            }
        }
    }
}

pub(super) fn clamp_to_slopes(env: &Env, map: &mut HeightMap, region: &Region, lifts: &[RailLift]) {
    let terrain = map.terrain;
    let beds = collect_beds(map, region, lifts);
    for (at, height, current, position) in raised_cells(map, region) {
        if (env.topology(position) & TUNNEL) != 0 {
            map.set_dst(at, height);
            continue;
        }
        let mut best: Option<usize> = None;
        let (mut near, mut near_distance) = ([0.0f32; 4], f32::MAX);
        for (l, (k, samples)) in beds.iter().enumerate() {
            if !lifts[*k].filled {
                continue;
            }
            if let Some((nearest, distance)) = try_get_nearest(samples, position, clamp_reach(&lifts[*k].rail)) {
                if !(distance >= near_distance) {
                    best = Some(l);
                    near = nearest;
                    near_distance = distance;
                }
            }
        }
        let Some(best) = best else { continue };
        let mut limit = f32::MAX;
        for (l, (k, samples)) in beds.iter().enumerate() {
            let rail = &lifts[*k].rail;
            let (nearest, distance) = if l == best {
                (near, near_distance)
            } else {
                match try_get_nearest(samples, position, clamp_reach(rail)) {
                    Some(found) => found,
                    None => continue,
                }
            };
            let margin = (rail.width as f64 * 0.5 + FILL_MARGIN as f64) as f32;
            let slope = FILL_SLOPE as f64 * max(distance - margin, 0.0) as f64;
            limit = min(limit, (bed_height(rail, nearest[1], distance) as f64 + slope) as f32);
            if l != best {
                let dx = near[0] - nearest[0];
                let dz = near[2] - nearest[2];
                let (wx, wz, width) = (dx as f64, dz as f64, rail.width as f64);
                let behind = (position.x as f64 - nearest[0] as f64) * wx
                    + (position.z as f64 - nearest[2] as f64) * wz;
                if distance > margin && wx * wx + wz * wz > width * width * 0.25 && behind < 0.0 {
                    limit = f32::MIN;
                    break;
                }
            }
        }
        let clamped = max(height, min(current, normalize_y(terrain, limit)));
        if clamped < current {
            map.set_dst(at, clamped);
        }
    }
}

/// `TryGetNearest` — `None` is `false`. Like `TryGetNearestDistance`, the closing test is against
/// the wide `radius * radius`.
fn try_get_nearest(samples: &[Sample], position: Vec3, radius: f32) -> Option<(Sample, f32)> {
    let mut best = radius * radius;
    let mut nearest = [0.0f32; 4];
    for sample in samples {
        let dx = position.x - sample[0];
        let dz = position.z - sample[2];
        let d2 = (dx as f64 * dx as f64 + dz as f64 * dz as f64) as f32;
        if !(d2 > best) {
            best = d2;
            nearest = *sample;
        }
    }
    let distance = sqrt(best);
    ((best as f64) < radius as f64 * radius as f64).then_some((nearest, distance))
}

fn bed_height(rail: &PathList, height: f32, distance: f32) -> f32 {
    let half_width = rail.width * 0.5;
    let inner_end = (half_width as f64 - rail.inner_padding as f64 - rail.inner_fade as f64) as f32;
    let t = inverse_lerp(half_width - rail.inner_padding, inner_end, distance);
    height + smooth_step(0.0, rail.terrain_offset, t)
}

pub(super) fn bed_radius(rail: &PathList) -> f32 {
    (rail.width as f64 * 0.5 + rail.outer_padding as f64) as f32
}

fn clamp_reach(rail: &PathList) -> f32 {
    (bed_radius(rail) as f64 + rail.outer_fade as f64 * 0.25) as f32
}
