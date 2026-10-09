//! The GJK simplex reductions and the f32 helpers they share with [`super::walk`].

use crate::unity::{cross_f32 as cross, dot_f32 as dot, v3, Vec3};

/// `Vector3.sqrMagnitude`, in true f32.
pub(super) fn sqr_magnitude(v: Vec3) -> f32 {
    dot(v, v)
}

/// `Det(a, b, c) = Dot(Cross(a, b), c)`.
fn det(a: Vec3, b: Vec3, c: Vec3) -> f32 {
    dot(cross(a, b), c)
}

/// The support point of a box in direction `direction`.
///
/// The running best updates on strict `>` from an initial `float.MinValue`, so ties keep the
/// *earlier* vertex and a NaN projection keeps the incumbent. Both matter: the corners of an
/// axis-aligned box tie constantly.
pub(super) fn support(vertices: &[Vec3; 8], direction: Vec3) -> Vec3 {
    let mut best = f32::MIN;
    let mut result = Vec3::default();
    for &vertex in vertices {
        let projection = dot(vertex, direction);
        if projection > best {
            best = projection;
            result = vertex;
        }
    }
    result
}

/// The GJK simplex — up to four points of the Minkowski difference, plus the outward direction and
/// the scaled distance the reduction leaves behind.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Simplex {
    pub(super) a: Vec3,
    pub(super) b: Vec3,
    pub(super) c: Vec3,
    pub(super) d: Vec3,
    pub(super) size: u32,
    pub(super) direction: Vec3,
    pub(super) scaled_distance: f32,
}

impl Simplex {
    fn point(&mut self) {
        self.direction = self.a;
        self.scaled_distance = sqr_magnitude(self.direction);
    }

    fn line(&mut self) {
        let v = self.b - self.a;
        let num = dot(v, v);
        if dot(-self.a, v) >= num {
            self.size = 1;
            self.a = self.b;
            self.point();
        } else {
            self.direction = cross(cross(v, self.a), v);
            self.scaled_distance = dot(self.direction, self.a);
        }
    }

    fn triangle(&mut self) {
        let (rhs, lhs) = (self.a - self.c, self.b - self.c);
        let mut n = cross(lhs, rhs);
        let (e1, e2) = (cross(lhs, n), cross(n, rhs));
        let (num, num2) = (dot(e1, self.b), dot(e2, self.c));
        if num < 0.0 {
            if num2 >= 0.0 || det(n, e1, self.c) < 0.0 {
                self.a = self.b;
            }
        } else if num2 >= 0.0 {
            let mut num3 = dot(self.c, n);
            if num3 < 0.0 {
                std::mem::swap(&mut self.a, &mut self.b);
                n = -n;
                num3 = 0.0 - num3;
            }
            self.direction = n;
            self.scaled_distance = num3;
            return;
        }
        self.b = self.c;
        self.size = 2;
        self.line();
    }

    /// The highest-risk reduction: nineteen sign tests on raw dots and determinants of
    /// unnormalised quantities, so one ulp anywhere upstream flips a branch and the walk picks a
    /// different face rather than drifting.
    ///
    /// Two things here look wrong and are not: the else path's three cases all perform the same
    /// relabel where the canonical GJK reference has three distinct ones, and the enclosure
    /// early-out leaves `size` at 4 — which is how [`distance2`](super::distance2) detects it. See
    /// docs/spec/GJK-SPEC.md.
    fn tetrahedron(&mut self) {
        let lhs = cross(self.a, self.b);
        let lhs2 = cross(self.b, self.c);
        let lhs3 = cross(self.c, self.a);
        let vector = v3(dot(lhs, self.d), dot(lhs2, self.d), dot(lhs3, self.d));
        if vector.x >= -1E-05 && vector.y >= -1E-05 && vector.z >= -1E-05 {
            self.direction = Vec3::default();
            return;
        }
        let flag = dot(lhs, self.d) >= 0.0;
        let flag2 = dot(lhs2, self.d) >= 0.0;
        let flag3 = dot(lhs3, self.d) >= 0.0;
        let vector2 = self.d - self.a;
        let vector3 = self.d - self.b;
        let vector4 = self.d - self.c;
        let vector5 = cross(vector2, vector3);
        let vector6 = cross(vector3, vector4);
        let vector7 = cross(vector4, vector2);
        let flag4 = det(vector5, vector2, self.d) >= 0.0;
        let flag5 = det(vector6, vector3, self.d) >= 0.0;
        let flag6 = det(vector7, vector4, self.d) >= 0.0;
        let flag7 = det(vector3, vector5, self.d) >= 0.0;
        let flag8 = det(vector4, vector6, self.d) >= 0.0;
        let flag9 = det(vector2, vector7, self.d) >= 0.0;
        let num = flag4 && flag7 && !flag;
        let flag10 = flag5 && flag8 && !flag2;
        let flag11 = flag6 && flag9 && !flag3;
        if num || flag10 || flag11 {
            if flag10 {
                self.a = self.b;
                self.b = self.c;
            } else if flag11 {
                self.b = self.c;
            }
        } else {
            let flag12 = dot(vector2, self.d) >= 0.0;
            let flag13 = dot(vector3, self.d) >= 0.0;
            let flag14 = dot(vector4, self.d) >= 0.0;
            let num2 = !flag4 && !flag9 && flag12;
            let flag15 = !flag5 && !flag7 && flag13;
            let flag16 = !flag6 && !flag8 && flag14;
            if num2 || flag15 || flag16 {
                self.a = self.b;
                self.b = self.c;
            }
        }
        self.c = self.d;
        self.size = 3;
        self.triangle();
    }

    pub(super) fn solve_distance(&mut self) {
        match self.size {
            1 => self.point(),
            2 => self.line(),
            3 => self.triangle(),
            _ => self.tetrahedron(),
        }
    }
}
