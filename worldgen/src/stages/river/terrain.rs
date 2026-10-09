//! `GenerateRiverTerrain` — order 27 at both sizes. Carves the river channels into the height map.
//!
//! One pass over the rivers in reverse order: each is smoothed vertically once (`Smoothen(8,
//! Vector3.up)` plus `RecalculateTangents`), then `AdjustTerrainHeight` cuts it in at full
//! intensity and full fade. `SmoothenLoops` is 1, so `Mathf.InverseLerp(1, 0, i)` is 1 on the only
//! iteration and the constant never varies.
//!
//! The smoothing is why the `-out` snapshot's `paths.bin` differs from the `-in` one: the stage
//! rewrites every river's node y in place before it carves, and those are the nodes every later
//! river stage reads.
//!
//! Size 1000 has no rivers, so this stage is a no-op there and only the 4500 run is evidence.

use crate::runtime::par::Par;
use crate::stagekit::path::PathList;
use crate::stagekit::{StageCtx, StageOut};
use crate::stagekit::terrain_carve::{self, HeightMap};
use crate::unity::UP;
use crate::{terrain::native, unity::slerp};

const SMOOTHEN_LOOPS: usize = 1;
const SMOOTHEN_Y: usize = 8;

pub(crate) fn run(ctx: &StageCtx) -> Result<StageOut, String> {
    let native = native::RustNative::load(ctx.dll)?;
    let noise = terrain_carve::simplex_unsigned(&native);

    let mut rivers = ctx.paths_of("River")?;
    let mut map = HeightMap::new(ctx.terrain, &ctx.input.height);

    carve(&mut map, &ctx.par, &mut rivers, &noise);

    // Nothing to claim when the world has no rivers: `paths.json` does not exist in that trace, so
    // an empty claim would only score against a truth that is not there.
    let paths = if rivers.is_empty() { Vec::new() } else { vec![("River", rivers)] };
    Ok(StageOut { height: Some(map.into_height()), paths, ..Default::default() })
}

pub(crate) fn carve(map: &mut HeightMap, par: &Par, rivers: &mut [PathList], noise: &dyn Fn(f32) -> f32) {
    let model = slerp::Model::default();
    for _ in 0..SMOOTHEN_LOOPS {
        for river in rivers.iter_mut().rev() {
            river.path.smoothen(SMOOTHEN_Y, UP);
            river.path.recalculate_tangents();
        }
        for river in rivers.iter().rev() {
            map.push();
            terrain_carve::adjust_terrain_height(map, par, river, &|_, _| 1.0, &|_, _| 1.0, true, noise, model);
            map.pop();
        }
    }
}

#[cfg(test)]
mod tests;
