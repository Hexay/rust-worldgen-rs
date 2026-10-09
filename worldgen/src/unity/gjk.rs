//! `OBB.SqrDistance` — the metric behind every `PlaceMonuments` candidate score. See docs/spec/GJK-SPEC.md.
//!
//! Two precision regimes meet in this file, and the boundary is the `Distance2` call itself.
//!
//! The `OBB` constructor is ordinary managed C#, so it follows [`crate::unity`]'s narrowing rules
//! and is built out of [`crate::unity::quat`]. `GJK.Distance2` is not: it is a Burst direct call, so on a
//! dedicated server the native body runs — f32 throughout, no FMA, no doubles. That is why the
//! helpers here are the narrow [`crate::unity::dot_f32`]/[`crate::unity::cross_f32`], rather than
//! `Vec3::dot` and `Vec3::sqr_magnitude`, which widen because Mono does.
//!
//! Nothing here normalises. `Direction` is an unnormalised outward normal and `ScaledDistance` a
//! dot product against it, so the tail divides by `|Direction|²` instead — see [`distance2`].
//!
//! The oracle is `MAPX_GJK_TRACE`, which has the game answer designed OBB pairs: a pair recorded
//! from a real stage exercises the whole iteration at once, so a miss could not be blamed on a
//! step. See `src/lab/oracle/boxes.rs` for the groups and docs/spec/PORT-SPEC.md §6 step 4 for the
//! deliberate breakages that prove the oracle can fail.

mod simplex;

use crate::unity::quat::{self, Quat};
use crate::unity::{dot_f32 as dot, v3, Vec3};
use simplex::{sqr_magnitude, support, Simplex};

const RIGHT: Vec3 = Vec3 { x: 1.0, y: 0.0, z: 0.0 };
const UP: Vec3 = Vec3 { x: 0.0, y: 1.0, z: 0.0 };
const FORWARD: Vec3 = Vec3 { x: 0.0, y: 0.0, z: 1.0 };

/// `UnityEngine.Bounds`. Stored as extents because that is what the `OBB` constructor reads;
/// `MonumentInfo.Bounds` is dumped as *size*, so it arrives through [`Bounds::from_size`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bounds {
    pub center: Vec3,
    pub extents: Vec3,
}

impl Bounds {
    /// `new Bounds(center, size)` — the constructor stores `size * 0.5f`, per component.
    pub fn from_size(center: Vec3, size: Vec3) -> Bounds {
        Bounds { center, extents: v3(size.x * 0.5, size.y * 0.5, size.z * 0.5) }
    }

    /// A PhysX `PxBounds3` handed back as `Collider.bounds`: centre and half-extent of the box.
    pub(crate) fn from_min_max(min: Vec3, max: Vec3) -> Bounds {
        Bounds {
            center: v3((min.x + max.x) * 0.5, (min.y + max.y) * 0.5, (min.z + max.z) * 0.5),
            extents: v3((max.x - min.x) * 0.5, (max.y - min.y) * 0.5, (max.z - min.z) * 0.5),
        }
    }

    pub(crate) fn min(&self) -> Vec3 {
        v3(self.center.x - self.extents.x, self.center.y - self.extents.y, self.center.z - self.extents.z)
    }

    pub(crate) fn max(&self) -> Vec3 {
        v3(self.center.x + self.extents.x, self.center.y + self.extents.y, self.center.z + self.extents.z)
    }

    /// `extents * 2` — not `max - min`, which rounds `center ± extents` first and can be an ulp off.
    pub(crate) fn size(&self) -> Vec3 {
        v3(self.extents.x * 2.0, self.extents.y * 2.0, self.extents.z * 2.0)
    }
}

/// Field order is the native layout: `rotation` `position` `extents` `forward` `right` `up`
/// `reject`. GJK reads only the middle five — `rotation` and `reject` are never touched, and are
/// kept because callers other than the distance test do read them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Obb {
    pub(crate) rotation: Quat,
    pub(crate) position: Vec3,
    pub(crate) extents: Vec3,
    pub(crate) forward: Vec3,
    pub(crate) right: Vec3,
    pub(crate) up: Vec3,
    pub(crate) reject: f32,
}

impl Obb {
    /// `OBB(Vector3 position, Vector3 scale, Quaternion rotation, Bounds bounds)`. Managed, so the
    /// rotations widen and narrow per component the way [`quat::Quat::rotate`] does.
    pub fn new(position: Vec3, scale: Vec3, rotation: Quat, bounds: Bounds) -> Obb {
        let extents = quat::scale(scale, bounds.extents);
        Obb {
            rotation,
            position: position + rotation.rotate(quat::scale(scale, bounds.center)),
            extents,
            forward: rotation.rotate(FORWARD),
            right: rotation.rotate(RIGHT),
            up: rotation.rotate(UP),
            reject: extents.sqr_magnitude(),
        }
    }

    /// `OBB.Contains(Vector3)` — the reject sphere, then `ClosestPoint(target) == target`.
    ///
    /// That equality is `Vector3.operator==`, a ~1e-5 *distance* test rather than an exact one, so
    /// a point just outside a face still counts as contained. Spelling it as "all three dots are
    /// within extents" would be a different predicate on the boundary.
    pub(crate) fn contains(&self, target: Vec3) -> bool {
        if (target - self.position).sqr_magnitude() > self.reject {
            return false;
        }
        crate::unity::lookrotation::approx_eq(self.closest_point(target), target)
    }

    /// `OBB.ClosestPoint`. Each axis is clamped to its extent independently; a target inside all
    /// three returns unchanged, which is what makes [`Obb::contains`] exact there.
    pub(crate) fn closest_point(&self, target: Vec3) -> Vec3 {
        let lhs = target - self.position;
        let mut result = self.position;
        let mut inside = [false; 3];
        for (i, (axis, extent)) in
            [(self.right, self.extents.x), (self.up, self.extents.y), (self.forward, self.extents.z)]
                .into_iter()
                .enumerate()
        {
            let dot = lhs.dot(axis);
            if dot > extent {
                result = result + axis * extent;
            } else if dot < -extent {
                result = result - axis * extent;
            } else {
                inside[i] = true;
                result = result + axis * dot;
            }
        }
        if inside == [true; 3] {
            return target;
        }
        result
    }

    /// `OBB(Vector3 position, Quaternion rotation, Bounds bounds)` — the scaleless constructor.
    /// `MonumentInfo.obbBounds` is built with this one in `Awake`, so a placed monument and the
    /// candidate it is measured against come from two different constructors.
    pub(crate) fn unscaled(position: Vec3, rotation: Quat, bounds: Bounds) -> Obb {
        Obb {
            rotation,
            position: position + rotation.rotate(bounds.center),
            extents: bounds.extents,
            forward: rotation.rotate(FORWARD),
            right: rotation.rotate(RIGHT),
            up: rotation.rotate(UP),
            reject: bounds.extents.sqr_magnitude(),
        }
    }

    /// Rebuilds an `OBB` from a dumped one: `position` and `extents` are taken as they were
    /// captured, and the three axes are re-derived from the rotation exactly as the constructor
    /// derived them. `MonumentInfo.obbBounds` is built once in `Awake`, so a transform moved
    /// afterwards leaves it stale — the dumped struct is the one `SqrDistance` actually receives,
    /// which is why it is read back rather than rebuilt from the transform.
    pub(crate) fn from_parts(position: Vec3, extents: Vec3, rotation: Quat) -> Obb {
        Obb {
            rotation,
            position,
            extents,
            forward: rotation.rotate(FORWARD),
            right: rotation.rotate(RIGHT),
            up: rotation.rotate(UP),
            reject: extents.sqr_magnitude(),
        }
    }

    /// Every field taken verbatim from a dump, deriving nothing.
    ///
    /// Preferred over [`Obb::from_parts`] wherever the axes were captured: `OBB.Transform` rewrites
    /// `rotation` and `extents` but leaves `forward`/`right`/`up` as they were, so re-deriving the
    /// axes from the quaternion reconstructs a box the game never had.
    pub(crate) fn from_fields(
        position: Vec3,
        extents: Vec3,
        rotation: Quat,
        forward: Vec3,
        right: Vec3,
        up: Vec3,
        reject: f32,
    ) -> Obb {
        Obb { rotation, position, extents, forward, right, up, reject }
    }

    /// `OBB.GetPoint` — a corner or face point in units of extent. Managed, so `x * extents.x`
    /// evaluates wide and narrows where it binds to `operator *(float, Vector3)`.
    pub(crate) fn get_point(&self, x: f32, y: f32, z: f32) -> Vec3 {
        let along = |scalar: f32, extent: f32| (scalar as f64 * extent as f64) as f32;
        ((self.position + self.right * along(x, self.extents.x))
            + self.up * along(y, self.extents.y))
            + self.forward * along(z, self.extents.z)
    }

    /// `OBB.SqrDistance(OBB)` — a one-line forward, kept as one.
    pub fn sqr_distance(&self, other: &Obb) -> f32 {
        distance2(self, other)
    }

    /// The eight corners, in the order the native code emits them: `x` is the outer bit, then `y`,
    /// then `z`, `+` before `-`. The accumulation is strictly `((position ± rx) ± uy) ± fz` —
    /// three roundings in that order, and reassociating it moves the last ulp.
    fn corners(&self) -> [Vec3; 8] {
        let (r, u, f) = (
            self.right * self.extents.x,
            self.up * self.extents.y,
            self.forward * self.extents.z,
        );
        [
            (self.position + r + u) + f,
            (self.position + r + u) - f,
            (self.position + r - u) + f,
            (self.position + r - u) - f,
            (self.position - r + u) + f,
            (self.position - r + u) - f,
            (self.position - r - u) + f,
            (self.position - r - u) - f,
        ]
    }
}

/// Which path an input took. A miss with the same walk as its neighbours is arithmetic; a miss
/// whose walk differs is a flipped branch, and the two want different investigations.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Walk {
    /// Iterations entered before the termination test broke out — 32 means it never converged.
    pub iterations: u32,
    /// Simplex size on exit. 4 is the enclosure case.
    pub size: u32,
    pub enclosed: bool,
}

/// `GJK.Distance2` — the squared distance between two boxes, `0` if they overlap or touch.
pub fn distance2(a: &Obb, b: &Obb) -> f32 {
    walk(a, b).0
}

/// [`distance2`], plus the path it took. Kept as one body so the scored function and the
/// instrumented one cannot drift apart.
pub fn walk(a: &Obb, b: &Obb) -> (f32, Walk) {
    let (av, bv) = (a.corners(), b.corners());

    let d0 = support(&av, UP) - support(&bv, -UP);
    let mut simplex =
        Simplex { a: d0, size: 1, direction: d0, scaled_distance: sqr_magnitude(d0), ..Default::default() };
    let mut num = simplex.scaled_distance;
    let mut path = Walk::default();

    for _ in 0..32 {
        let w = support(&av, -simplex.direction) - support(&bv, simplex.direction);
        let num2 = dot(simplex.a - w, simplex.direction);
        // Written as the C# has it: a NaN fails the `<` and keeps iterating rather than breaking.
        if num2 * num2.abs() < 1E-08 * num {
            break;
        }
        path.iterations += 1;
        match simplex.size {
            1 => simplex.b = w,
            2 => simplex.c = w,
            _ => simplex.d = w,
        }
        simplex.size += 1;
        simplex.solve_distance();
        num = sqr_magnitude(simplex.direction);
        if simplex.size == 4 {
            simplex.scaled_distance = 0.0;
            path.enclosed = true;
            break;
        }
    }
    path.size = simplex.size;

    if num == 0.0 {
        return (0.0, path);
    }
    // `(s*s)/num`, not `s*(s/num)` — two roundings, in that order.
    ((simplex.scaled_distance * simplex.scaled_distance) / num, path)
}

#[cfg(test)]
mod tests;
