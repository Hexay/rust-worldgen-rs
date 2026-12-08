//! `TerrainFootprint` — the `PrefabAttribute` build 288 added to all five placers.
//!
//! A rock carries an authored ring in its own space. The attribute rasterises the band around that
//! ring and raises the ground under it to the ring's plane, so a rock no longer stands proud of a
//! gutter it happens to span. `CheckTerrainFootprint` can also reject a placement whose gap is too
//! wide — but **`RejectAboveGap` is 0 on all 23 footprints in the bundle**, so today the gate never
//! rejects and every behavioural difference comes from [`Footprint::fill`].
//!
//! That fill is what moves placements. `PlaceCliffsUniform` walks the map eight times at
//! `ObjectDistance * 128 .. * 1`, and the fills from the coarse passes are in the height map the
//! fine ones sample — so one raised cell changes which later sites pass their anchors, though no
//! site is rejected directly.
//!
//! Transcribed from `snapshots/src/Assembly-CSharp/TerrainFootprint.cs` at build 25129933. The
//! geometry arrives through [`crate::prefab::terrainfootprint::bake`]; nothing here reads a capture.

use crate::math::mathx::short2float;
use crate::unity::quat::Quat;
use crate::terrain::sample;
use crate::math::mathx::float2short_mono;
use crate::terrain::Terrain;
use crate::unity::{self, v3, Vec3};

/// One footprint's authored geometry and tunables, as baked.
#[derive(Clone, Debug)]
pub(crate) struct Footprint {
    /// `worldPosition`/`worldRotation`, which `PrefabAttribute.PreProcess` reads off the attribute's
    /// transform while the prefab sits at the origin — so this pair is the offset from the prefab
    /// root that `EnsureRootRing` hangs the ring off.
    pub(crate) position: Vec3,
    pub(crate) rotation: Quat,
    pub(crate) ring: Vec<Vec3>,
    pub(crate) center: Vec3,
    pub(crate) run_starts: Vec<i32>,
    pub(crate) run_closed: Vec<bool>,
    pub(crate) fill_offset: f32,
    pub(crate) max_fill: f32,
    pub(crate) reject_above_gap: f32,
    pub(crate) rim_width: f32,
    pub(crate) feather: f32,
    pub(crate) opacity: f32,
    pub(crate) fill_interior: bool,
    pub(crate) max_tilt_degrees: f32,
}

/// An inclusive rectangle of height-map cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CellRect {
    pub(crate) min_x: i32,
    pub(crate) max_x: i32,
    pub(crate) min_z: i32,
    pub(crate) max_z: i32,
}

impl CellRect {
    pub(crate) fn overlaps(&self, other: &CellRect) -> bool {
        self.min_x <= other.max_x
            && other.min_x <= self.max_x
            && self.min_z <= other.max_z
            && other.min_z <= self.max_z
    }
}

/// The height map a footprint reads. **Read-only on purpose**: [`Footprint::check`] is called with
/// the stage's sampler still alive, so it may not hold a mutable borrow of the same array, and
/// [`Footprint::fill`] takes the array directly for its one write pass.
///
/// One array, not the game's `src`/`dst` pair: the port models a modifier's write as immediately
/// visible, which is the convention [`crate::prefab::terrainmodifier`] already runs on.
pub(crate) struct HeightMap<'a> {
    pub(crate) terrain: &'a Terrain,
    pub(crate) height: &'a [i16],
}

impl HeightMap<'_> {
    fn res(&self) -> i32 {
        self.terrain.height_res
    }

    /// `TerrainHeightMap.GetHeight(int x, int z)` — world metres, not normalised.
    fn get_height(&self, x: i32, z: i32) -> f32 {
        get_height(self.terrain, self.height, x, z)
    }
}

fn get_height(terrain: &Terrain, height: &[i16], x: i32, z: i32) -> f32 {
    sample::denormalize_y(terrain, short2float(height[(z * terrain.height_res + x) as usize]))
}

impl Footprint {
    fn has_ring(&self) -> bool {
        self.ring.len() >= 2
    }

    /// `GetTilt` — the angle between world up and the placement's own up.
    fn tilt(&self, rotation: Quat) -> f32 {
        v3(0.0, 1.0, 0.0).angle(rotation.rotate(v3(0.0, 1.0, 0.0)))
    }

    fn is_active(&self, rotation: Quat) -> bool {
        self.has_ring() && self.tilt(rotation) <= self.max_tilt_degrees
    }

    fn run_count(&self) -> usize {
        if self.run_starts.is_empty() {
            1
        } else {
            self.run_starts.len()
        }
    }

    /// `GetRun`. An empty `RunStarts` is one closed run over the whole ring — **not** zero runs,
    /// which is what an `is_empty()` guard in the caller would produce.
    fn run(&self, run: usize) -> (usize, usize, bool) {
        let points = self.ring.len() as i32;
        if self.run_starts.is_empty() {
            return (0, self.ring.len(), true);
        }
        let start = unity::clamp_int(self.run_starts[run], 0, points);
        let end = match self.run_starts.get(run + 1) {
            Some(next) => unity::clamp_int(*next, start, points),
            None => points,
        };
        let closed = self.run_closed.get(run).copied().unwrap_or(false);
        (start as usize, end as usize, closed)
    }

    /// `MeasureGap` — the worst lift any *interior* texel would need. Feather texels are excluded,
    /// which is what makes the rejection about the ground under the rock rather than beside it.
    pub(crate) fn measure_gap(&self, map: &HeightMap, pos: Vec3, rot: Quat, scale: Vec3) -> f32 {
        let mut worst = 0.0f32;
        self.for_each_band_texel(map, pos, rot, scale, &mut |_, _, lift, inside| {
            if inside && lift > worst {
                worst = lift;
            }
        });
        worst
    }

    /// `CheckTerrainFootprint` — `RejectAboveGap <= 0` disables rejection, which is every footprint
    /// shipped today.
    pub(crate) fn check(&self, map: &HeightMap, pos: Vec3, rot: Quat, scale: Vec3) -> bool {
        if self.reject_above_gap <= 0.0 {
            return true;
        }
        self.measure_gap(map, pos, rot, scale) <= self.reject_above_gap
    }

    /// `Fill` — three passes over the same band, exactly as the C# does it.
    ///
    /// The passes are not redundant and cannot be merged: the second needs the bounding rectangle
    /// the first measures, and the third writes only after the second has taken the **maximum** lift
    /// per cell. A cell the band visits twice (two segments of one run) would otherwise be raised
    /// against the height its own first visit had just written.
    ///
    /// Returns the rectangle of height cells it may have written, `None` when it wrote nothing —
    /// what a caller caching reads of the height map invalidates against.
    pub(crate) fn fill(
        &self,
        terrain: &Terrain,
        height: &mut [i16],
        pos: Vec3,
        rot: Quat,
        scale: Vec3,
    ) -> Option<CellRect> {
        if self.opacity <= 0.0 {
            return None;
        }
        let (min_x, max_x, min_z, max_z) = {
            let (mut min_x, mut max_x) = (i32::MAX, i32::MIN);
            let (mut min_z, mut max_z) = (i32::MAX, i32::MIN);
            let map = HeightMap { terrain, height };
            self.for_each_band_texel(&map, pos, rot, scale, &mut |x, z, lift, _| {
                if lift > 0.0 {
                    min_x = min_x.min(x);
                    max_x = max_x.max(x);
                    min_z = min_z.min(z);
                    max_z = max_z.max(z);
                }
            });
            if min_x > max_x {
                return None;
            }
            (min_x, max_x, min_z, max_z)
        };

        let width = (max_x - min_x + 1) as usize;
        let mut lifts = vec![0.0f32; width * (max_z - min_z + 1) as usize];
        {
            let map = HeightMap { terrain, height };
            self.for_each_band_texel(&map, pos, rot, scale, &mut |x, z, lift, _| {
                if lift > 0.0 {
                    let at = (z - min_z) as usize * width + (x - min_x) as usize;
                    if lift > lifts[at] {
                        lifts[at] = lift;
                    }
                }
            });
        }

        for z in min_z..=max_z {
            for x in min_x..=max_x {
                let lift = lifts[(z - min_z) as usize * width + (x - min_x) as usize];
                if lift <= 0.0 {
                    continue;
                }
                let y = get_height(terrain, height, x, z)
                    + unity::min((lift as f64 * self.opacity as f64) as f32, self.max_fill);
                // `RaiseHeight(x, z, height, 1f)`. `SmoothStep(from, to, 1)` is exactly `to`, so the
                // opacity argument collapses to the `max` — which is the whole point of `Raise` over
                // `Set` where two footprints overlap, and the reason a footprint can never cut.
                let at = (z * terrain.height_res + x) as usize;
                let existing = short2float(height[at]);
                height[at] = float2short_mono(unity::max(existing, sample::normalize_y(terrain, y)));
            }
        }
        Some(CellRect { min_x, max_x, min_z, max_z })
    }

    /// `ForEachBandTexel` — the band around every segment of every run, plus the interior fan.
    ///
    /// `action` takes `(x, z, lift, inside)`. `inside` is the rim side of the ring, which only
    /// [`Footprint::measure_gap`] distinguishes.
    fn for_each_band_texel(
        &self,
        map: &HeightMap,
        pos: Vec3,
        rot: Quat,
        scale: Vec3,
        action: &mut dyn FnMut(i32, i32, f32, bool),
    ) {
        if !self.is_active(rot) {
            return;
        }
        let offset = self.fill_offset;
        let rim = unity::max(self.rim_width, 0.01);
        let feather = unity::max(self.feather, 0.01);
        // 27148878: `rot * (worldRotation * Vector3.up)`; an identity `worldRotation` gives the old value bit for bit.
        let normal = rot.rotate(self.rotation.rotate(v3(0.0, 1.0, 0.0)));
        if normal.y.abs() < 0.0001 {
            return;
        }

        // `EnsureRootRing`, inline: the cache exists in the C# because one attribute instance is
        // re-queried across placements, and recomputing it is cheaper here than owning the mutation.
        let root = |point: Vec3| self.position + self.rotation.rotate(point);
        let center = pos + rot.rotate(crate::unity::quat::scale(root(self.center), scale));
        let ring: Vec<Vec3> =
            self.ring.iter().map(|p| pos + rot.rotate(crate::unity::quat::scale(root(*p), scale))).collect();

        for run in 0..self.run_count() {
            let (start, end, closed) = self.run(run);
            let points = end - start;
            if points < 2 {
                continue;
            }
            let interior_filled = self.fill_interior && closed && points >= 3;
            let segments = if closed { points } else { points - 1 };
            for k in 0..segments {
                let a = ring[start + k];
                let b = ring[start + (k + 1) % points];
                sweep_segment(map, a, b, center, normal, offset, rim, feather, interior_filled, action);
            }
            if interior_filled {
                for l in 0..points {
                    let a = ring[start + l];
                    let b = ring[start + (l + 1) % points];
                    fan_triangle(map, center, a, b, normal, offset, action);
                }
            }
        }
    }
}

pub(crate) mod bake;
mod raster;
use raster::{fan_triangle, sweep_segment};

#[cfg(test)]
mod tests;
