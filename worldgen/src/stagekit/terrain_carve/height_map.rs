use crate::math::mathx::float2short_mono;
use crate::terrain::sample::Sampler;
use crate::unity::slerp;
use crate::terrain::Terrain;
use crate::unity::smooth_step;

use super::writes::Write;

/// `TerrainHeightMap` reduced to what a carve touches: the `src`/`dst` pair, `Push`/`Pop`, the
/// quad `ForEach`, and the `SmoothStep` blend in `SetHeight(x, z, height, opacity)`.
pub(crate) struct HeightMap<'a> {
    pub(crate) terrain: &'a Terrain,
    pub(crate) res: i32,
    src: Vec<i16>,
    /// Equal to `src` whenever not pushed — see [`HeightMap::push`].
    dst: Vec<i16>,
    pushed: bool,
    /// Cells written to `dst` since the last push, the only ones `pop` has to fold back.
    dirty: Vec<u32>,
}

impl<'a> HeightMap<'a> {
    pub(crate) fn new(terrain: &'a Terrain, height: &[i16]) -> Self {
        HeightMap {
            terrain,
            res: terrain.height_res,
            src: height.to_vec(),
            dst: Vec::new(),
            pushed: false,
            dirty: Vec::new(),
        }
    }

    pub(crate) fn into_height(self) -> Vec<i16> {
        self.src
    }

    /// `src` is what `GetHeight` reads, and the only view that is coherent outside a `Push`/`Pop`.
    pub(crate) fn height(&self) -> &[i16] {
        &self.src
    }

    /// `dst = src`, without the copy. `dst` is kept equal to `src` outside a push — nothing stores
    /// unpushed, and `pop` folds back every cell the push wrote — so only the first push
    /// allocates. A whole-map copy per push/pop is far too costly for a carve that touches one strip.
    pub(crate) fn push(&mut self) {
        if !self.pushed {
            if self.dst.len() != self.src.len() {
                self.dst = self.src.clone();
            }
            self.pushed = true;
        }
    }

    pub(crate) fn pop(&mut self) {
        if self.pushed {
            for &index in &self.dirty {
                self.src[index as usize] = self.dst[index as usize];
            }
            self.dirty.clear();
            self.pushed = false;
        }
    }

    /// `SetHeight`'s stores into `dst`, in the order given. Pushed only: unpushed, a store would
    /// have to land in `src` and be seen by the next read, which a precomputed list cannot honour.
    pub(super) fn store(&mut self, writes: &[Write]) {
        assert!(self.pushed, "a carve stores between Push and Pop");
        for &(index, value) in writes {
            self.dst[index as usize] = value;
            self.dirty.push(index);
        }
    }
}

/// `SetHeight(x, z, height, opacity)`'s value: `SmoothStep` from the cell's `src` height.
pub(super) fn blended(src: &[i16], index: usize, height: f32, opacity: f32) -> i16 {
    float2short_mono(smooth_step(crate::math::mathx::short2float(src[index]), height, opacity))
}

/// A `Sampler` over a height map the carve is mutating, for the stages that re-read their own
/// output between passes.
pub(crate) fn sampler<'a, 'b: 'a>(
    map: &'a HeightMap<'b>,
    input: &'a crate::terrain::context::Context,
) -> Sampler<'a> {
    Sampler {
        terrain: map.terrain,
        height: map.height(),
        topology: &input.topology,
        biome: &input.biome,
        splat: &input.splat,
        placement: input.placement.as_deref(),
        slerp: slerp::Model::default(),
        wide_normals: false,
        disc: Default::default(),
    }
}
