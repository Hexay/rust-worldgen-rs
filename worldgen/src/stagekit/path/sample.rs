//! Sampling a `PathInterpolator` by distance along it.

use super::PathInterpolator;
use crate::unity::Vec3;

impl PathInterpolator {
    /// `PathInterpolator.StepSize`, set by `RecalculateLength` and read only by
    /// [`Self::get_point_cubic_hermite`]. It divides by `Points.Length` — the node **count**, not
    /// the number of segments — so it is one node's worth shorter than the mean segment.
    pub(crate) fn step_size(&self) -> f32 {
        (self.length as f64 / self.points.len() as f64) as f32
    }

    /// `distance / Length * (count - 1)`, stored to a `float` local, so it narrows once.
    fn fractional_index(&self, distance: f32, count: usize) -> f32 {
        (distance as f64 / self.length as f64 * (count - 1) as f64) as f32
    }

    /// `PathInterpolator.GetPointCubicHermite(float distance)`.
    ///
    /// `num`, `num3`, `num4` and `num5` are `float` locals, so `t`, `t2` and `t3` each round. The
    /// four blend weights are **not** locals — they are arguments to `operator *(float, Vector3)`,
    /// so each is evaluated wide and narrows once at the call. Spelling them in f32 rounds three
    /// times per weight instead; see docs/guides/BIT-EXACT-METHOD.md on the four narrowing points.
    pub(crate) fn get_point_cubic_hermite(&self, distance: f32) -> Vec3 {
        let last = self.points.len() - 1;
        if self.length == 0.0 {
            return self.points[0];
        }
        let _ = last;
        let position = self.fractional_index(distance, self.points.len());
        if position <= self.min_index() as f32 {
            return self.start_point();
        }
        if position >= self.max_index() as f32 {
            return self.end_point();
        }

        let i = position as i32 as usize;
        let size = self.step_size();
        let (p0, p1) = (self.points[i], self.points[i + 1]);
        let (m0, m1) = (self.tangents[i] * size, self.tangents[i + 1] * size);

        let t = position - i as f32;
        let t2 = (t as f64 * t as f64) as f32;
        let t3 = (t as f64 * t2 as f64) as f32;
        let (t, t2, t3) = (t as f64, t2 as f64, t3 as f64);
        p0 * ((2.0 * t3 - 3.0 * t2 + 1.0) as f32)
            + m0 * ((t3 - 2.0 * t2 + t) as f32)
            + p1 * ((-2.0 * t3 + 3.0 * t2) as f32)
            + m1 * ((t3 - t2) as f32)
    }

    /// `PathInterpolator.GetPoint(float distance)` — the polyline sample the non-spline paths use.
    pub(crate) fn get_point(&self, distance: f32) -> Vec3 {
        if self.length == 0.0 {
            return self.start_point();
        }
        let position = self.fractional_index(distance, self.points.len());
        if position <= self.min_index() as f32 {
            return self.start_point();
        }
        if position >= self.max_index() as f32 {
            return self.end_point();
        }
        let i = position as i32 as usize;
        self.points[i].lerp(self.points[i + 1], position - i as f32)
    }

    /// `PathInterpolator.GetTangent(float distance)` — a `Vector3.Slerp` between the bracketing
    /// tangents, not a normalised lerp, which is why it needs the calibrated `slerp` model.
    ///
    /// The out-of-range guard compares against the *point* indices while `position` is scaled by
    /// the tangent count; the two arrays are always the same length, so it does not bite.
    pub(crate) fn get_tangent(&self, distance: f32, model: crate::unity::slerp::Model) -> Vec3 {
        if self.length == 0.0 {
            return self.points[0];
        }
        let position = self.fractional_index(distance, self.tangents.len());
        if position <= self.min_index() as f32 {
            return self.start_tangent();
        }
        if position >= self.max_index() as f32 {
            return self.end_tangent();
        }
        let i = position as i32 as usize;
        model.slerp(self.tangents[i], self.tangents[i + 1], position - i as f32)
    }
}
