//! The smoothen/resample/retangent sequence every layout stage ends with.

use super::PathInterpolator;
use crate::unity::{lerp_unclamped, round_to_int, Vec3};

impl PathInterpolator {
    /// Two interleaved passes per iteration — evens then odds — so each pass reads neighbours the
    /// other has already moved. A single sequential pass is a different filter.
    pub(crate) fn smoothen(&mut self, iterations: usize, multipliers: Vec3) {
        self.smoothen_filtered(iterations, multipliers, None);
    }

    /// `Smoothen(int, Vector3, Func<int, float>)`. The filter is evaluated inside the sweep, so it
    /// sees points this pass has already moved — `GenerateRailTerrain` relies on that.
    pub(crate) fn smoothen_filtered(
        &mut self,
        iterations: usize,
        multipliers: Vec3,
        filter: Option<&dyn Fn(&[Vec3], usize) -> f32>,
    ) {
        let last = self.points.len() - 1;
        for _ in 0..iterations {
            let mut index = if self.circular { 0 } else { 1 };
            while index <= last.saturating_sub(1) {
                self.smoothen_index(index, multipliers, filter);
                index += 2;
            }
            let mut index = if self.circular { 1 } else { 2 };
            while index <= last.saturating_sub(1) {
                self.smoothen_index(index, multipliers, filter);
                index += 2;
            }
        }
    }

    fn smoothen_index(
        &mut self,
        i: usize,
        multipliers: Vec3,
        filter: Option<&dyn Fn(&[Vec3], usize) -> f32>,
    ) {
        let multipliers = match filter {
            Some(filter) => multipliers * filter(&self.points, i),
            None => multipliers,
        };
        let previous = if i == 0 { self.points.len() - 2 } else { i - 1 };
        let (before, current, after) = (self.points[previous], self.points[i], self.points[i + 1]);

        const ONE: Vec3 = Vec3 { x: 1.0, y: 1.0, z: 1.0 };
        let mut smoothed = (before + current + current + after) * 0.25;
        if multipliers != ONE {
            smoothed.x = lerp_unclamped(current.x, smoothed.x, multipliers.x);
            smoothed.y = lerp_unclamped(current.y, smoothed.y, multipliers.y);
            smoothed.z = lerp_unclamped(current.z, smoothed.z, multipliers.z);
        }

        self.points[i] = smoothed;
        if i == 0 {
            let last = self.points.len() - 1;
            self.points[last] = self.points[0];
        }
    }

    /// Walks the polyline emitting a node every `distance`, where `distance` is first rounded to
    /// a whole number of segments. `Vector3.Lerp` clamps, and the carry `travelled` is reset
    /// rather than reduced, both of which the node positions depend on.
    pub(crate) fn resample(&mut self, distance: f32) {
        let total = self.polyline_length();
        let count = round_to_int(total / distance);
        if count < 2 {
            return;
        }
        let distance = total / (count - 1) as f32;

        let mut resampled: Vec<Vec3> = Vec::with_capacity(count as usize);
        let mut travelled = 0.0f32;
        for i in 0..self.points.len() - 1 {
            let mut from = self.points[i];
            let to = self.points[i + 1];
            let mut remaining = (to - from).magnitude();

            if i == 0 {
                resampled.push(from);
            }
            // Wide: a comparison is not one of Mono's four narrowing points, so `travelled +
            // remaining` is evaluated in f64 and only the stores below round. Spelled in f32 the
            // sum rounds first, and the two disagree wherever that rounding crosses `distance`.
            while (travelled as f64 + remaining as f64) > distance as f64 {
                let step = distance - travelled;
                from = from.lerp(to, step / remaining);
                resampled.push(from);
                travelled = 0.0;
                remaining -= step;
            }
            travelled += remaining;

            if i + 1 == self.points.len() - 1 && travelled > distance * 0.5 {
                resampled.push(to);
            }
        }

        if resampled.len() >= 2 {
            self.points = resampled;
        }
    }

    pub(crate) fn recalculate_tangents(&mut self) {
        let count = self.points.len();
        self.tangents = (0..count)
            .map(|i| {
                let previous = match i.checked_sub(1) {
                    Some(index) => index,
                    None if self.circular => count - 2,
                    None => 0,
                };
                let next = if i + 1 > count - 1 {
                    if self.circular {
                        1
                    } else {
                        count - 1
                    }
                } else {
                    i + 1
                };
                (self.points[next] - self.points[previous]).normalized()
            })
            .collect();
        self.recalculate_length();
    }

    pub(crate) fn recalculate_length(&mut self) {
        self.length = self.polyline_length();
    }

    fn polyline_length(&self) -> f32 {
        (0..self.points.len() - 1)
            .map(|i| (self.points[i + 1] - self.points[i]).magnitude())
            .fold(0.0, |total, segment| total + segment)
    }
}
