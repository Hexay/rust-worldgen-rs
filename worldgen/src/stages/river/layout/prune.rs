use super::RIVER_SPACING_SQR;
use crate::stagekit::path::PathList;
use crate::terrain::sample::Sampler;
use crate::unity::{self, Vec3};

/// Drops rivers that exceed the per-map count, run too close to an already-kept river, or reuse a
/// 16 m cell another river already claimed. Rivers ending in jungle are exempt from the count.
pub(super) fn prune(sampler: &Sampler, rivers: &mut Vec<PathList>) {
    const JUNGLE: i32 = 16;
    let limit = if sampler.terrain.size <= 4000 { 2 } else { 3 };
    let cells = (sampler.terrain.size / 16) as usize;

    let mut claimed = vec![false; cells * cells];
    let mut kept = 0;
    let mut index = 0;

    while index < rivers.len() {
        let exempt = sampler.get_biome_max_type(rivers[index].path.end_point()) == JUNGLE;
        if kept >= limit && !exempt {
            rivers.remove(index);
            continue;
        }

        let too_close = rivers[..index].iter().any(|other| {
            rivers[index].path.points.iter().any(|node| {
                other.path.points.iter().any(|existing| too_close_3d(*node, *existing))
            })
        });
        if too_close {
            rivers.remove(index);
            continue;
        }

        let cell_of = |node: &Vec3| {
            let x = unity::clamp_int(
                (sampler.normalize_x(node.x) * cells as f32) as i32,
                0,
                cells as i32 - 1,
            );
            let z = unity::clamp_int(
                (sampler.normalize_z(node.z) * cells as f32) as i32,
                0,
                cells as i32 - 1,
            );
            (x as usize, z as usize)
        };

        if rivers[index].path.points.iter().any(|node| {
            let (x, z) = cell_of(node);
            claimed[z * cells + x]
        }) {
            rivers.remove(index);
            continue;
        }

        // Marks the L-shaped step between consecutive nodes, not just the cells they land in.
        let (mut previous_x, mut previous_z) = (None, None);
        for node in &rivers[index].path.points {
            let (x, z) = cell_of(node);
            if let Some(px) = previous_x {
                claimed[z * cells + px] = true;
            }
            if let Some(pz) = previous_z {
                claimed[pz * cells + x] = true;
            }
            claimed[z * cells + x] = true;
            previous_x = Some(x);
            previous_z = Some(z);
        }

        if !exempt {
            kept += 1;
        }
        index += 1;
    }
}

/// The start gate ignores height; the prune does not. Both use the same `270400f` literal.
pub(super) fn too_close_2d(a: Vec3, b: Vec3) -> bool {
    (a - b).sqr_magnitude_2d() < RIVER_SPACING_SQR
}

pub(super) fn too_close_3d(a: Vec3, b: Vec3) -> bool {
    (a - b).sqr_magnitude() < RIVER_SPACING_SQR
}
