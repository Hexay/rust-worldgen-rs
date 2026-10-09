//! `GenerateCliffTopology` — "Cliff Topology", order 107 at size 1000 and 108 at size 4500.
//!
//! Two sweeps over the whole topology map, at splat resolution:
//!
//! 1. every cell not already carrying `FILTER` gets `CLIFF` set when the height map's slope is
//!    over 30 degrees or splat channel 3 is over 0.4, and cleared otherwise. The clear is real
//!    here: the scene sets `KeepExisting` to false in both captures, though the field defaults to
//!    true in code.
//! 2. `ImageProcessing.Dilate2D` runs a radius-1 sliding maximum of `CLIFF | CLIFF_SIDE`, rows
//!    first and then columns, marking every cell it covers that is not itself `CLIFF`.
//!
//! Both sweeps read and write the same array — `TerrainMap.src` and `dst` alias until someone
//! calls `Push`, and nothing before this stage does. That matters twice. In sweep 1 each cell
//! reads and writes only itself, so the aliasing is invisible. In sweep 2 it is the whole point:
//! `CLIFF_SIDE` is in the dilation's own source mask, so the column pass dilates what the row pass
//! wrote. Both properties live on [`imageprocessing::dilate_2d`].

use crate::terrain::sample::coordinate;
use crate::terrain::imageprocessing;
use crate::formats::json::Value;
use crate::terrain::sample::Sampler;
use crate::unity::slerp;
use crate::stagekit::{StageCtx, StageOut};
use crate::terrain::identity_terrain;
use crate::unity::{v3, UP};

/// `GenerateCliffTopology.filter` — cells already claimed by these topologies are left alone.
const FILTER: i32 = 8389632;
const CLIFF: i32 = 2;
const CLIFF_SIDE: i32 = 4194304;
/// `Dilate2D`'s `srcmask`, 4194306.
const DILATE_MASK: i32 = CLIFF | CLIFF_SIDE;
const DILATE_RADIUS: usize = 1;

const SLOPE_CUTOFF: f32 = 30.0;
const SPLAT_CUTOFF: f32 = 0.4;
/// `GetSplat(normX, normZ, 8)` — a single power-of-two channel, so channel 3 alone.
const SPLAT_MASK: i32 = 8;

pub(crate) fn run(ctx: &StageCtx) -> Result<StageOut, String> {
    // Serialised on the scene component; the class default is true, which is not what ships.
    let keep_existing = match ctx.fields.get("KeepExisting") {
        Some(Value::Bool(value)) => *value,
        _ => true,
    };

    let res = ctx.terrain.splat_res;
    let cells = (res * res) as usize;
    if ctx.input.topology.len() != cells {
        return Err(format!("topology is {} cells, expected {cells}", ctx.input.topology.len()));
    }

    let terrain = identity_terrain(ctx.terrain)?;
    // Built per worker rather than shared: `Sampler` carries a disc-query cache and so is `!Sync`.
    // It is eight references, so a construction per worker is free — do not hoist this out.
    let sampler = || Sampler {
        terrain: &terrain,
        height: &ctx.input.height,
        topology: &ctx.input.topology,
        biome: &ctx.input.biome,
        splat: &ctx.input.splat,
        placement: None,
        slerp: slerp::Model::default(),
        wide_normals: true,
        disc: Default::default(),
    };

    // Hoisted: the search behind it costs ~30 `acos` calls, and it is the same for every cell.
    let steep_cosine = crate::unity::angle_threshold(SLOPE_CUTOFF);

    let mut map = ctx.input.topology.clone();
    // Row-aligned chunks so `norm_z` is computed once per row, as the serial loop did. Each cell
    // reads and writes only its own entry of `map` and reads nothing the sweep writes, so the split
    // changes no arithmetic — the same argument `par` rests on for the erosion passes.
    ctx.profile.time_over("slope sweep", (res * res) as u64, || {
        ctx.par.map1(&mut map, res as usize, |base, part| {
            let sampler = sampler();
            let first_row = base as i32 / res;
            for (local_row, row) in part.chunks_mut(res as usize).enumerate() {
                let norm_z = coordinate(first_row + local_row as i32, res);
                for (x, cell) in row.iter_mut().enumerate() {
                    let norm_x = coordinate(x as i32, res);
                    // `World.Procedural` is true during generation, so only the mask arm survives.
                    if *cell & FILTER != 0 {
                        continue;
                    }
                    let normal = sampler.get_normal(v3(norm_x, 0.0, norm_z));
                    let steep = UP.angle_exceeds(normal, steep_cosine, SLOPE_CUTOFF);
                    let splat = sampler.get_splat_norm(norm_x, norm_z, SPLAT_MASK);
                    if steep || splat > SPLAT_CUTOFF {
                        *cell |= CLIFF;
                    } else if !keep_existing {
                        *cell &= !CLIFF;
                    }
                }
            }
        })
    });

    ctx.profile.time_over("dilate", (res * res) as u64, || dilate(&mut map, res as usize));
    Ok(StageOut { topology: Some(map), ..Default::default() })
}

/// `ImageProcessing.Dilate2D(map, res, res, 4194306, 1, action)`.
fn dilate(map: &mut [i32], res: usize) {
    imageprocessing::dilate_2d(map, res, res, DILATE_MASK, DILATE_RADIUS, |map, first, second| {
        mark(map, first * res + second)
    });
}

fn mark(map: &mut [i32], at: usize) {
    if map[at] & CLIFF == 0 {
        map[at] |= CLIFF_SIDE;
    }
}

#[cfg(test)]
mod tests;
