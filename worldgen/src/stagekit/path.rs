//! `PathInterpolator` and the `PathList` metadata a layout stage attaches to it.
//!
//! Shared by every layout stage, not just rivers: roads, rails and powerlines all end with the
//! same smoothen/resample/retangent sequence.

use crate::stagekit::StageCtx;
use crate::unity::{self, Vec3};

pub(crate) mod adjust;
pub mod dump;
pub(crate) mod mesh;
mod placement;
mod resample;
mod sample;
pub(crate) mod sidemark;
#[cfg(test)]
mod tests;

#[derive(Clone, Debug)]
pub(crate) struct PathInterpolator {
    pub(crate) points: Vec<Vec3>,
    pub(crate) tangents: Vec<Vec3>,
    pub(crate) circular: bool,
    pub(crate) length: f32,
    /// `MinIndex`/`MaxIndex`, once something has moved them off their defaults.
    ///
    /// `None` is the default pair `(0, Points.Length - 1)`, which is where every layout stage
    /// leaves them — `Resample` resets them and nothing else in that tier touches them. The object
    /// placers do: `TrimStart`/`TrimEnd` walk the first quarter of the path looking for a spot the
    /// start object fits, move the index there, spawn against the trimmed path, and `ResetTrims`
    /// puts it back. Held as an option so that the accessors below are unchanged for every caller
    /// that never trims.
    pub(crate) trim: Option<(i32, i32)>,
}

impl PathInterpolator {
    pub(crate) fn new(points: Vec<Vec3>) -> Self {
        let circular = points[0].distance(points[points.len() - 1]) < 0.1;
        PathInterpolator { points, tangents: Vec::new(), circular, length: 0.0, trim: None }
    }

    /// `MinIndex`.
    pub(crate) fn min_index(&self) -> i32 {
        self.trim.map_or(0, |t| t.0)
    }

    /// `MaxIndex`, which is `DefaultMaxIndex` until a trim moves it.
    pub(crate) fn max_index(&self) -> i32 {
        self.trim.map_or_else(|| self.default_max_index(), |t| t.1)
    }

    /// `StartOffset` — how far along the path the trimmed start sits, in metres. An expression-bodied
    /// property, so Mono multiplies and divides wide and narrows once at the return.
    pub(crate) fn start_offset(&self) -> f32 {
        self.offset_of(self.min_index())
    }

    /// `EndOffset`, narrowed like [`Self::start_offset`].
    pub(crate) fn end_offset(&self) -> f32 {
        self.offset_of(self.default_max_index() - self.max_index())
    }

    fn offset_of(&self, indices: i32) -> f32 {
        (self.length as f64 * indices as f64 / self.default_max_index() as f64) as f32
    }

    /// `ResetTrims`.
    pub(crate) fn reset_trims(&mut self) {
        self.trim = None;
    }

    pub(crate) fn start_point(&self) -> Vec3 {
        self.points[self.min_index() as usize]
    }

    pub(crate) fn end_point(&self) -> Vec3 {
        self.points[self.max_index() as usize]
    }

    /// `DefaultMaxIndex`. `MinIndex`/`MaxIndex` are only ever left at their defaults on a procgen
    /// path — `Resample` resets them — so the whole index family collapses to the point count.
    pub(crate) fn default_max_index(&self) -> i32 {
        self.points.len() as i32 - 1
    }

    /// `GetPointByIndex` — wraps on a circular path, clamps otherwise. Not the same accessor as
    /// [`Self::get_point_index`], which clamps in both cases; `GetTangentByIndex` uses that one, so
    /// on a ring road the point and its tangent disagree about what index -1 means.
    pub(crate) fn get_point_by_index(&self, index: i32) -> Vec3 {
        let count = self.points.len() as i32;
        if !self.circular {
            return self.points[unity::clamp_int(index, 0, count - 1) as usize];
        }
        self.points[(((index % count) + count) % count) as usize]
    }

    /// `GetPoint(int)`.
    pub(crate) fn get_point_index(&self, index: i32) -> Vec3 {
        if self.length == 0.0 || index <= self.min_index() {
            return self.start_point();
        }
        if index >= self.max_index() {
            return self.end_point();
        }
        self.points[index as usize]
    }

    /// `GetTangentByIndex`.
    pub(crate) fn get_tangent_by_index(&self, index: i32) -> Vec3 {
        (self.get_point_index(index + 1) - self.get_point_index(index - 1)).normalized()
    }

    pub(crate) fn start_tangent(&self) -> Vec3 {
        self.tangents[self.min_index() as usize]
    }

    pub(crate) fn end_tangent(&self) -> Vec3 {
        self.tangents[self.max_index() as usize]
    }
}

/// One generated path plus the carving parameters the terrain stages later read off it.
#[derive(Clone, Debug)]
pub struct PathList {
    pub name: String,
    pub(crate) path: PathInterpolator,
    pub(crate) spline: bool,
    pub(crate) start: bool,
    pub(crate) end: bool,
    pub(crate) width: f32,
    pub(crate) inner_padding: f32,
    pub(crate) outer_padding: f32,
    pub(crate) inner_fade: f32,
    pub(crate) outer_fade: f32,
    pub(crate) random_scale: f32,
    pub(crate) mesh_offset: f32,
    pub(crate) terrain_offset: f32,
    pub(crate) splat: i32,
    pub(crate) topology: i32,
    /// `PathList.Hierarchy` — 0 for a ring, 1 for a trunk, 2 and up for a minor road.
    ///
    /// `PlaceRoadObjects` skips every road from 2 up, so defaulting it to 0 puts telephone poles down
    /// every lane.
    ///
    /// The game assigns it as a literal at each creation site and leaves it at C#'s default
    /// elsewhere, which is why most sites here spell 0 explicitly rather than deriving anything.
    pub(crate) hierarchy: i32,
}

/// The `kind` lists via [`StageCtx::paths_of`] — never `input_dir`, which a trace-free run lacks —
/// with `Length` recomputed from the polyline as the game's tangent pass does, so a drifted
/// recorded length cannot move a carve.
pub(crate) fn read_remeasured(ctx: &StageCtx, kind: &str) -> Result<Vec<PathList>, String> {
    let mut lists = ctx.paths_of(kind)?;
    for list in &mut lists {
        list.path.recalculate_length();
    }
    Ok(lists)
}

/// `PathList.GetRadius`. `noise` is `Noise.SimplexUnsigned`, which is `snoise1_32 * 0.5 + 1` and
/// so spans [0.5, 1.5] rather than [0, 1] — the lerp it feeds is routinely extrapolated.
pub(crate) fn get_radius(
    distance: f32,
    length: f32,
    base_radius: f32,
    random_scale: f32,
    scale_width_with_length: bool,
    noise: &dyn Fn(f32) -> f32,
) -> f32 {
    use crate::unity::{lerp, max, sqrt};

    let mut base_radius = base_radius;
    if scale_width_with_length {
        let t = sqrt(max(0.0, length - distance) / 100.0);
        let taper = if length > 0.0 { lerp(3.0, 1.0, t) } else { 1.0 };
        let growth = lerp(1.0, 8.0, distance / 1000.0);
        // `baseRadius * num2 * num` — two multiplies, one store, so Mono rounds once.
        base_radius = (base_radius as f64 * growth as f64 * taper as f64) as f32;
    }
    lerp(base_radius, base_radius * random_scale, noise(distance * 0.005))
}

/// `PathList.GetDepth` — the same noise ride as [`get_radius`], but the length taper is a plain
/// 1x-to-3x ramp with no square root and no `length` term.
pub(crate) fn get_depth(
    distance: f32,
    base_depth: f32,
    random_scale: f32,
    scale_width_with_length: bool,
    noise: &dyn Fn(f32) -> f32,
) -> f32 {
    use crate::unity::lerp;

    let mut base_depth = base_depth;
    if scale_width_with_length {
        base_depth *= lerp(1.0, 3.0, distance / 1000.0);
    }
    lerp(base_depth, base_depth * random_scale, noise(distance * 0.005))
}
