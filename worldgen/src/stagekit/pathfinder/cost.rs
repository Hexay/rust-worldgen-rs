use super::{Index, PathFinder, Point};

impl PathFinder {
    pub(crate) fn cost(&self, a: Point) -> i32 {
        let mut cost = self.at(a);
        let mut push = 0;
        if self.blocked_points_additional.contains(&a) {
            cost = i32::MAX;
        }
        if cost == i32::MAX {
            return cost;
        }
        if self.push_multiplier > 0 {
            let mut distance = if self.push_radius > 0 {
                (self.heuristic(a, self.push_point) - self.push_radius).max(0)
            } else {
                self.push_distance * 2
            };
            for extra in &self.push_points_additional {
                distance = distance.min(self.heuristic(a, *extra));
            }
            // `Mathf.Max(0f, PushDistance - num3) / (float)PushDistance` is one float local, so the
            // quotient narrows once; the `PushMultiplier * num4` product narrows at CeilToInt's
            // float parameter, before the ceiling is taken in double.
            let factor = (crate::unity::max(0.0, (self.push_distance - distance) as f32) as f64
                / self.push_distance as f64) as f32;
            push = if self.push_multiplier != i32::MAX {
                (((self.push_multiplier as f64 * factor as f64) as f32) as f64).ceil() as i32
            } else if factor > 0.0 {
                i32::MAX
            } else {
                0
            };
        }
        if push == i32::MAX {
            return push;
        }
        cost.wrapping_add(push)
    }

    /// `Cost(Point, Node)` — a 10 000 surcharge for stepping back beside the *grandparent*, which is
    /// what keeps a diagonal search from zig-zagging.
    pub(super) fn cost_from(&self, a: Point, previous: Index) -> i32 {
        let cost = self.cost(a);
        let mut penalty = 0;
        if cost != i32::MAX && self.directional {
            if let Some(back) = self.nodes[previous].next {
                if self.heuristic(a, self.nodes[back].point) <= 1 {
                    penalty = 10000;
                }
            }
        }
        cost.wrapping_add(penalty)
    }

    pub(super) fn heuristic_walkable(&self, a: Point) -> i32 {
        if self.at(a) != i32::MAX {
            0
        } else {
            1
        }
    }

    pub(crate) fn heuristic(&self, a: Point, b: Point) -> i32 {
        let dx = (a.x - b.x).abs();
        let dy = (a.y - b.y).abs();
        if self.diagonals {
            dx.max(dy)
        } else {
            dx + dy
        }
    }

    pub(crate) fn heuristic_list(&self, a: Point, b: &[Point]) -> i32 {
        b.iter().fold(i32::MAX, |best, &p| best.min(self.heuristic(a, p)))
    }
}
