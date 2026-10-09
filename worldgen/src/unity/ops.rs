use std::ops::{Add, Div, Mul, Neg, Sub};

use super::{v2, v3, Vec2, Vec3};

macro_rules! elementwise {
    ($trait:ident, $method:ident, $op:tt) => {
        impl $trait for Vec3 {
            type Output = Vec3;
            fn $method(self, rhs: Vec3) -> Vec3 {
                v3(self.x $op rhs.x, self.y $op rhs.y, self.z $op rhs.z)
            }
        }
        impl $trait for Vec2 {
            type Output = Vec2;
            fn $method(self, rhs: Vec2) -> Vec2 {
                v2(self.x $op rhs.x, self.y $op rhs.y)
            }
        }
    };
}

elementwise!(Add, add, +);
elementwise!(Sub, sub, -);

impl Mul<f32> for Vec3 {
    type Output = Vec3;
    fn mul(self, rhs: f32) -> Vec3 {
        v3(self.x * rhs, self.y * rhs, self.z * rhs)
    }
}

// Division is the one elementwise operator that needs the wide intermediate: f32 add/sub/mul are
// exact in f64 so narrowing afterwards cannot differ, but a quotient can double-round.
impl Div<f32> for Vec3 {
    type Output = Vec3;
    fn div(self, rhs: f32) -> Vec3 {
        let (x, y, z) = self.wide();
        let rhs = rhs as f64;
        v3((x / rhs) as f32, (y / rhs) as f32, (z / rhs) as f32)
    }
}

impl Mul<f32> for Vec2 {
    type Output = Vec2;
    fn mul(self, rhs: f32) -> Vec2 {
        v2(self.x * rhs, self.y * rhs)
    }
}

impl Neg for Vec3 {
    type Output = Vec3;
    fn neg(self) -> Vec3 {
        v3(-self.x, -self.y, -self.z)
    }
}
