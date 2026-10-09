use super::{cos, lerp, sin, v2, Vec2, DEG_2_RAD, EPSILON};

impl Vec2 {
    pub(crate) fn magnitude(self) -> f32 {
        let (x, y) = (self.x as f64, self.y as f64);
        (x * x + y * y).sqrt() as f32
    }

    pub(crate) fn normalized(self) -> Vec2 {
        let magnitude = self.magnitude();
        if !(magnitude > EPSILON) {
            return Vec2::default();
        }
        let magnitude = magnitude as f64;
        v2((self.x as f64 / magnitude) as f32, (self.y as f64 / magnitude) as f32)
    }

    /// `Vector2Ex.Rotate`, counter-clockwise, degrees. `f` narrows because `Mathf.Sin` takes a
    /// `float` parameter.
    pub(crate) fn rotate(self, degrees: f32) -> Vec2 {
        let radians = (degrees as f64 * DEG_2_RAD as f64) as f32;
        let (sin, cos) = (sin(radians) as f64, cos(radians) as f64);
        let (x, y) = (self.x as f64, self.y as f64);
        v2((x * cos - y * sin) as f32, (y * cos + x * sin) as f32)
    }

    pub(crate) fn lerp(self, other: Vec2, t: f32) -> Vec2 {
        v2(lerp(self.x, other.x, t), lerp(self.y, other.y, t))
    }
}
