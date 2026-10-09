//! A convex `MeshCollider`: PhysX cooks the mesh into a hull, and `raycast_convexMesh` clips the ray
//! against the hull's polygon planes — no triangles, no barycentrics.
//!
//! <!-- spec: PhysX-4.1/physx/source/geomutils/src/GuRaycastTests.cpp#raycast_convexMesh -->
//! ```cpp
//! const Cm::Matrix34 world2vertexSkew = convexGeom.scale.getInverse() * pose.getInverse();
//! const PxVec3 vrayOrig = world2vertexSkew.transform(rayOrigin);
//! const PxVec3 vrayDir = world2vertexSkew.rotate(rayDir);
//! for(PxU32 i=0;i<nPolys;i++) {
//!     const PxReal distToPlane = vertSpacePlane.distance(vrayOrig);
//!     const PxReal dn = vertSpacePlane.n.dot(vrayDir);
//!     const PxReal distAlongRay = -distToPlane/dn;
//!     if(distToPlane > 0.0f) originInsideAllPlanes = false;
//!     if(dn > 1E-7f) earliestExit = selectMin(earliestExit, distAlongRay);
//!     else if(dn < -1E-7f) { if(distAlongRay > latestEntry) latestEntry = distAlongRay; }
//!     else if(distToPlane > 0.0f) return 0;
//! }
//! if(originInsideAllPlanes) { hit.position = rayOrigin; return 1; }
//! if(latestEntry < earliestExit && latestEntry > 0.0f && latestEntry < maxDist-1e-5f) {
//!     const PxVec3 pointOnPlane = vrayOrig + latestEntry * vrayDir;
//!     hit.position = pose.transform(convexGeom.scale.toMat33() * pointOnPlane);
//! }
//! ```
//!
//! `vrayDir` is NOT renormalised, unlike the triangle path, so `maxDist` is compared against a
//! vertex-space parameter. The planes come from cooking (quickhull + `ConvexMeshBuilder`), which the
//! `physx` feature compiles from PhysX's own source; see `physx/convex.cpp`.

use crate::unity::physx::raycast::{mat33_from_quat, pose_rotation, rotate, rotate_inv};
use crate::unity::physx::Object;
use crate::unity::quat::quat;
use crate::unity::{v3, Vec3};

/// `raycast_convexMesh` as compiled from PhysX 4.1's scalar source; the hit's world y.
///
/// Unity's `PxMeshScale` rotation is the identity, so `toMat33()` is exactly `diag(s)` and both
/// matrix products reduce to scaling rows: `world2vertexSkew` is `diag(1/s) · PxMat33(q*)` with
/// translation `diag(1/s) · q.rotateInv(-p)`, and the hit is `q.rotate(diag(s) · point) + p`.
pub(crate) fn cast(hull: &Hull, object: &Object, origin: Vec3, direction: Vec3, max_distance: f32, scale: Vec3) -> Option<f32> {
    let q = pose_rotation(object);
    let p = object.position;
    let inv = v3(1.0 / scale.x, 1.0 / scale.y, 1.0 / scale.z);
    let row = |c: Vec3| v3(inv.x * c.x, inv.y * c.y, inv.z * c.z);
    let [c0, c1, c2] = mat33_from_quat(quat(-q.x, -q.y, -q.z, q.w)).map(row);
    let t = row(rotate_inv(q, v3(-p.x, -p.y, -p.z)));
    // `PxMat33 * v` is `column0*v.x + column1*v.y + column2*v.z`, left-associated.
    let m33 = |v: Vec3| {
        v3(
            c0.x * v.x + c1.x * v.y + c2.x * v.z,
            c0.y * v.x + c1.y * v.y + c2.y * v.z,
            c0.z * v.x + c1.z * v.y + c2.z * v.z,
        )
    };
    let o = m33(origin);
    let o = v3(o.x + t.x, o.y + t.y, o.z + t.z);
    let d = m33(direction);

    let dot = |n: [f32; 4], v: Vec3| n[0] * v.x + n[1] * v.y + n[2] * v.z;
    let mut inside = true;
    let (mut latest_entry, mut earliest_exit) = (-f32::MAX, f32::MAX);
    for &plane in &hull.planes {
        let dist_to_plane = dot(plane, o) + plane[3];
        let dn = dot(plane, d);
        let along = -dist_to_plane / dn;
        if dist_to_plane > 0.0 {
            inside = false;
        }
        if dn > 1e-7 {
            // `selectMin(a, b)` is `a < b ? a : b`.
            earliest_exit = if earliest_exit < along { earliest_exit } else { along };
        } else if dn < -1e-7 {
            if along > latest_entry {
                latest_entry = along;
            }
        } else if dist_to_plane > 0.0 {
            return None;
        }
    }
    if inside {
        return Some(origin.y);
    }
    if !(latest_entry < earliest_exit && latest_entry > 0.0 && latest_entry < max_distance - 1e-5) {
        return None;
    }
    let point = v3(o.x + latest_entry * d.x, o.y + latest_entry * d.y, o.z + latest_entry * d.z);
    let scaled = v3(scale.x * point.x, scale.y * point.y, scale.z * point.z);
    Some(rotate(q, scaled).y + p.y)
}

/// PhysX's world box for a convex collider, before Unity's `Bounds` round trip. Unity sets
/// `PxConvexMeshGeometryFlag::eTIGHT_BOUNDS`, so `Gu::computeBounds` (GuBounds.cpp:272-324) takes
/// min/max over every hull vertex through `PxMat33Padded(q)·diag(s)`, adds the position, then
/// re-centres at inflation 1 — `c ± (max-min)*0.5`, which is not the identity in f32.
pub(crate) fn tight_bounds(hull: &Hull, object: &Object, scale: Vec3) -> Option<(Vec3, Vec3)> {
    let [r0, r1, r2] = crate::unity::physx::raycast::mat33_padded(pose_rotation(object));
    // `isNonIdentity(scale)` gates `computeScaledMatrix`, whose product is exactly a column scale.
    let scaled = |c: Vec3, s: f32| if scale == v3(1.0, 1.0, 1.0) { c } else { v3(c.x * s, c.y * s, c.z * s) };
    let (c0, c1, c2) = (scaled(r0, scale.x), scaled(r1, scale.y), scaled(r2, scale.z));
    // `multiply3x3V`: column0*x, + column1*y, + column2*z.
    let mut points = hull.vertices.iter().map(|v| {
        v3(
            c0.x * v.x + c1.x * v.y + c2.x * v.z,
            c0.y * v.x + c1.y * v.y + c2.y * v.z,
            c0.z * v.x + c1.z * v.y + c2.z * v.z,
        )
    });
    let first = points.next()?;
    // `minps`/`maxps` return the second operand unless the first is strictly smaller/larger.
    let pick_min = |a: f32, b: f32| if a < b { a } else { b };
    let pick_max = |a: f32, b: f32| if a > b { a } else { b };
    let (lo, hi) = points.fold((first, first), |(lo, hi), v| {
        (
            v3(pick_min(lo.x, v.x), pick_min(lo.y, v.y), pick_min(lo.z, v.z)),
            v3(pick_max(hi.x, v.x), pick_max(hi.y, v.y), pick_max(hi.z, v.z)),
        )
    });
    let p = object.position;
    let (lo, hi) = (v3(lo.x + p.x, lo.y + p.y, lo.z + p.z), v3(hi.x + p.x, hi.y + p.y, hi.z + p.z));
    let c = v3((hi.x + lo.x) * 0.5, (hi.y + lo.y) * 0.5, (hi.z + lo.z) * 0.5);
    let e = v3((hi.x - lo.x) * 0.5, (hi.y - lo.y) * 0.5, (hi.z - lo.z) * 0.5);
    Some((v3(c.x - e.x, c.y - e.y, c.z - e.z), v3(c.x + e.x, c.y + e.y, c.z + e.z)))
}

/// A cooked hull: what the raycast reads, plus the vertices `Collider.bounds` is taken over.
#[derive(Clone, Debug, Default)]
pub struct Hull {
    /// `(n.x, n.y, n.z, d)` per polygon, in cooked order.
    pub planes: Vec<[f32; 4]>,
    pub vertices: Vec<Vec3>,
}

/// `PxConvexFlag` bits.
pub(crate) mod flag {
    pub(crate) const COMPUTE_CONVEX: u32 = 1 << 1;
    #[cfg(test)]
    pub(crate) const CHECK_ZERO_AREA_TRIANGLES: u32 = 1 << 2;
    #[cfg(test)]
    pub(crate) const PLANE_SHIFTING: u32 = 1 << 5;
    #[cfg(test)]
    pub(crate) const SHIFT_VERTICES: u32 = 1 << 8;
}

/// `PxCookingParams` for a convex, defaulted as `PxCookingParams(PxTolerancesScale())` sets them.
#[cfg_attr(not(feature = "physx"), allow(dead_code))] // read only by the PhysX FFI and its tests
#[derive(Clone, Copy, Debug)]
pub struct Cooking {
    pub(crate) flags: u32,
    pub(crate) vertex_limit: u32,
    pub(crate) area_test_epsilon: f32,
    pub(crate) plane_tolerance: f32,
    pub(crate) gauss_map_limit: u32,
}

impl Default for Cooking {
    fn default() -> Self {
        Cooking {
            flags: flag::COMPUTE_CONVEX,
            vertex_limit: 255,
            area_test_epsilon: 0.06,
            plane_tolerance: 0.0007,
            gauss_map_limit: 32,
        }
    }
}

#[cfg(feature = "physx")]
extern "C" {
    fn px_cook_convex(
        verts: *const f32,
        nverts: i32,
        flags: u32,
        vertex_limit: u32,
        area_test_epsilon: f32,
        plane_tolerance: f32,
        gauss_map_limit: u32,
        out_planes: *mut f32,
        out_npolys: *mut i32,
        out_verts: *mut f32,
        out_nverts: *mut i32,
        out_center_extents: *mut f32,
    ) -> i32;
}

#[cfg(all(test, feature = "physx"))]
extern "C" {
    fn px_raycast_convex(
        q4: *const f32,
        p3: *const f32,
        scale3: *const f32,
        srot4: *const f32,
        planes: *const f32,
        npolys: i32,
        origin3: *const f32,
        dir3: *const f32,
        max_dist: f32,
        out_pos: *mut f32,
    ) -> i32;
}

/// PhysX's own convex cooking over `points`.
#[cfg(feature = "physx")]
pub fn cook_physx(points: &[Vec3], cooking: Cooking) -> Option<Hull> {
    let mut planes = vec![0.0f32; 256 * 4];
    let mut verts = vec![0.0f32; 256 * 3];
    let (mut npolys, mut nverts, mut ce) = (0i32, 0i32, [0.0f32; 6]);
    // SAFETY: `points` is `len` `repr(C)` `Vec3`s, read as 3 floats each; the outputs are sized to the
    // 256-polygon / 255-vertex cap `px_cook_convex` states in physx/convex.cpp, and `ce` to its 6.
    let ok = unsafe {
        px_cook_convex(
            points.as_ptr() as *const f32,
            points.len() as i32,
            cooking.flags,
            cooking.vertex_limit,
            cooking.area_test_epsilon,
            cooking.plane_tolerance,
            cooking.gauss_map_limit,
            planes.as_mut_ptr(),
            &mut npolys,
            verts.as_mut_ptr(),
            &mut nverts,
            ce.as_mut_ptr(),
        )
    };
    (ok != 0).then(|| Hull {
        planes: (0..npolys as usize).map(|i| [planes[i * 4], planes[i * 4 + 1], planes[i * 4 + 2], planes[i * 4 + 3]]).collect(),
        vertices: (0..nverts as usize).map(|i| crate::unity::v3(verts[i * 3], verts[i * 3 + 1], verts[i * 3 + 2])).collect(),
    })
}

#[cfg(not(feature = "physx"))]
pub fn cook_physx(_points: &[Vec3], _cooking: Cooking) -> Option<Hull> {
    None
}

/// `raycast_convexMesh` compiled from PhysX's headers over `hull`; the hit's world y.
#[cfg(all(test, feature = "physx"))]
pub(crate) fn cast_physx(hull: &Hull, object: &Object, origin: Vec3, direction: Vec3, max_distance: f32, scale: Vec3) -> Option<f32> {
    let q = super::raycast::pose_rotation(object);
    let p = object.position;
    let flat: Vec<f32> = hull.planes.iter().flatten().copied().collect();
    let mut out = [0.0f32; 3];
    // SAFETY: each pointer is to as many floats as `px_raycast_convex` indexes (4/3/3, `npolys * 4`,
    // 3/3, 3 out) — the temporaries last the statement — and it takes the null `srot4` as identity.
    let hit = unsafe {
        px_raycast_convex(
            [q.x, q.y, q.z, q.w].as_ptr(),
            [p.x, p.y, p.z].as_ptr(),
            [scale.x, scale.y, scale.z].as_ptr(),
            std::ptr::null(),
            flat.as_ptr(),
            hull.planes.len() as i32,
            [origin.x, origin.y, origin.z].as_ptr(),
            [direction.x, direction.y, direction.z].as_ptr(),
            max_distance,
            out.as_mut_ptr(),
        )
    };
    (hit != 0).then_some(out[1])
}

#[cfg(all(test, not(feature = "physx")))]
pub(crate) fn cast_physx(_hull: &Hull, _object: &Object, _origin: Vec3, _direction: Vec3, _max_distance: f32, _scale: Vec3) -> Option<f32> {
    None
}
