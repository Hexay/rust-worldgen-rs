//! Ray-triangle intersection against a `MeshCollider`, as `AddToHeightMap.Apply` casts it — PhysX
//! 4.1's BV4 `raycast_triangleMesh` transcribed from source, exact on every captured object.
//!
//! How the spelling below was settled, and every variant it beat: see docs/spec/NATIVE-READING.md §"PhysX
//! raycast investigation log".

#[cfg(test)]
mod tests;
mod transform;
mod triangle;

#[cfg(test)]
pub(crate) use transform::multiply_point;
pub(crate) use transform::physx_bounds;
pub(crate) use transform::{mat33_from_quat, mat33_padded, pose_rotation, rotate, rotate_inv};
use triangle::triangle_physx_with;

use crate::unity::physx::Object;
use crate::unity::quat::Quat;
use crate::unity::{v3, Vec3};

/// How to carry the triangle test's arithmetic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Arith {
    /// f32, one rounding per operation, as the source reads.
    Plain,
    /// f64 throughout, narrowing only the result. Diagnostic; PhysX is f32. See [`triangle::triangle_wide`].
    Wide,
    /// [`Arith::Plain`] with the u/v limits widened by the mesh's own [`geom_epsilon`], as BV4's
    /// `RayTriOverlapT` does (`enlargeCoeff = mGeomEpsilon*det`).
    GeomEps,
}

/// The `enlarge` argument PhysX passes to `intersectRayTriangle`, which is **not** a constant.
///
/// `MeshBulider::computeLocalBounds` derives it from the mesh's own local AABB at cooking time and
/// serialises it into the mesh, so every object has its own:
///
/// <!-- spec: PhysX-4.1/physxcooking/src/mesh/MeshBuilder.cpp#computeLocalBounds -->
/// ```cpp
/// PxReal geomEpsilon = 0.0f;
/// for (PxU32 i = 0; i < 3; i++)
///     geomEpsilon = PxMax(geomEpsilon, PxMax(PxAbs(localBounds.maximum[i]), PxAbs(localBounds.minimum[i])));
/// geomEpsilon *= powf(2.0f, -22.0f);
/// ```
///
/// Recomputable here because the bound is over the mesh-local vertices, which the capture holds.
pub(crate) fn geom_epsilon(object: &Object) -> f32 {
    let mut e = 0.0f32;
    for v in &object.vertices {
        for c in [v.x, v.y, v.z] {
            e = e.max(c.abs());
        }
    }
    e * (2.0f32).powi(-22)
}

/// [`cast_mode`]'s skew pipeline with the triangle test carried in f64. Diagnostic — see
/// [`triangle::triangle_wide`].
pub(crate) fn cast_skew_wide(
    object: &Object,
    origin: Vec3,
    direction: Vec3,
    max_distance: f32,
    scale: Vec3,
) -> Option<f32> {
    skew_full_in(object, origin, direction, max_distance, scale, Arith::Wide, None, None).map(|h| h.point.y)
}

/// `PxRaycastHit` as `Collider.Raycast` reports it: `distance`, `point`, `faceIndex`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Hit {
    pub(crate) distance: f32,
    pub(crate) point: Vec3,
    pub(crate) triangle: usize,
    /// The triangle test's `t`, in the space the midphase compares it in.
    pub(crate) local: f32,
    /// `maxDist` in that space, before any tolerance is added.
    pub(crate) reach: f32,
}

/// One culled BV4 triangle test with the `geom_epsilon` widening, and the hit point in BV4's
/// association. For callers that hold their own mesh-local triangles; see [`skew_full_in`].
pub(crate) fn bv4_triangle(origin: Vec3, direction: Vec3, abc: [Vec3; 3], enlarge: f32) -> Option<(f32, Vec3)> {
    let (t, u, v) = triangle_physx_with(origin, direction, abc[0], abc[1], abc[2], Arith::GeomEps, enlarge)?;
    Some((t, impact(u, v, abc)))
}

/// BV4's association, NOT the `(1-u-v)*p0 + u*p1 + v*p2` the RTree midphase uses and that BV4's own
/// comment still quotes: `p0` is added LAST.
fn impact(u: f32, v: f32, abc: [Vec3; 3]) -> Vec3 {
    let w = 1.0f32 - u - v;
    v3(
        u * abc[1].x + v * abc[2].x + w * abc[0].x,
        u * abc[1].y + v * abc[2].y + w * abc[0].y,
        u * abc[1].z + v * abc[2].z + w * abc[0].z,
    )
}

/// Which raycast [`cast_mode`] runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Mode {
    /// `PxMeshScale::isIdentity()`'s shortcut — BV4's matrix path at a bitwise unit scale.
    pub(crate) identity: bool,
    /// BV4's `mGeomEpsilon` widening of the u/v limits. See [`Arith::GeomEps`].
    pub(crate) geom_eps: bool,
}

impl Mode {
    /// What the stage runs. `geom_eps` decides only grazes just outside an edge
    /// (`replay_height_variants`).
    pub(crate) const DEFAULT: Mode = Mode { identity: true, geom_eps: true };
}

/// The nearest front-facing hit within `max_distance`, as a world y, under `mode`, over only the
/// triangles `tris` names when given — ascending ordinals, so the nearest-hit tie-break is unchanged.
/// See `stages::proc_objects::trigrid`.
pub(crate) fn cast_mode(
    object: &Object,
    origin: Vec3,
    direction: Vec3,
    max_distance: f32,
    scale: Vec3,
    mode: Mode,
    tris: Option<&[u32]>,
) -> Option<f32> {
    cast_hit(object, origin, direction, max_distance, scale, mode, tris).map(|h| h.point.y)
}

/// [`cast_mode`] with the whole hit.
pub(crate) fn cast_hit(
    object: &Object,
    origin: Vec3,
    direction: Vec3,
    max_distance: f32,
    scale: Vec3,
    mode: Mode,
    tris: Option<&[u32]>,
) -> Option<Hit> {
    let arith = if mode.geom_eps { Arith::GeomEps } else { Arith::Plain };
    let pose = (!mode.identity).then(|| (pose_rotation(object), object.position));
    skew_full_in(object, origin, direction, max_distance, scale, arith, pose, tris)
}

/// `Midphase::raycastTriangleMesh` for a scaled mesh, as PhysX 4.1 performs it: the inverse scale
/// and inverse pose folded into one matrix, the ray pushed into **unscaled vertex space**, the
/// direction renormalised there, and the hit rebuilt barycentrically before scaling and posing out.
///
/// <!-- spec: PhysX-4.1/geomutils/src/mesh/GuMidphaseRTree.cpp#raycast_triangleMesh_RTREE -->
/// ```cpp
/// world2vertexSkew = meshGeom.scale.getInverse() * pose.getInverse();
/// orig = world2vertexSkew.transform(rayOrigin);
/// dir = world2vertexSkew.rotate(rayDir);
/// {
///     distCoeff = dir.normalize();
///     maxDist *= distCoeff;
///     maxDist += 1e-3f;
///     distCoeff = 1.0f / distCoeff;
/// }
/// ```
#[allow(clippy::too_many_arguments)]
fn skew_full_in(
    object: &Object,
    origin: Vec3,
    direction: Vec3,
    max_distance: f32,
    scale: Vec3,
    arith: Arith,
    pose: Option<(Quat, Vec3)>,
    tris: Option<&[u32]>,
) -> Option<Hit> {
    // The matrix and the translation must come from ONE rotation. An override is already the exact
    // quaternion to use — renormalising it would undo the displacement the caller is testing.
    let q = match pose {
        Some((q, _)) => q,
        None => pose_rotation(object),
    };
    let p = pose.map_or(object.position, |(_, p)| p);

    // `diag(1/s) * PxMat33(conj q)`: the analytic inverse. The binary's cofactor inverse of the
    // forward matrix is a different f32 matrix and scored worse — see docs/spec/NATIVE-READING.md.
    let inv_s = v3(1.0 / scale.x, 1.0 / scale.y, 1.0 / scale.z);
    let [m0, m1, m2] = {
        let [r0, r1, r2] = mat33_from_quat(crate::unity::quat::quat(-q.x, -q.y, -q.z, q.w));
        let scaled = |c: Vec3| v3(inv_s.x * c.x, inv_s.y * c.y, inv_s.z * c.z);
        [scaled(r0), scaled(r1), scaled(r2)]
    };
    // `PxMat33::operator*` is `column0*v.x + column1*v.y + column2*v.z`, left-associated.
    let m33 = |v: Vec3| {
        v3(
            (m0.x * v.x + m1.x * v.y) + m2.x * v.z,
            (m0.y * v.x + m1.y * v.y) + m2.y * v.z,
            (m0.z * v.x + m1.z * v.y) + m2.z * v.z,
        )
    };
    let mt = {
        let tp = rotate_inv(q, v3(-p.x, -p.y, -p.z));
        v3(inv_s.x * tp.x, inv_s.y * tp.y, inv_s.z * tp.z)
    };

    // `raycast_triangleMesh_BV4` skips the skew for a unit scale: `setupWorldMatrix` puts `PxMat33(q)`
    // and `p` in a `PxMat44`, and `inverseTransform` is `c·origin - c·p` per axis — two dots
    // subtracted, not a rotation of `origin - p`. Only the skew path adds `1e-3` to the reach.
    let identity = scale == v3(1.0, 1.0, 1.0) && pose.is_none();
    let columns = mat33_from_quat(q);
    let dot3 = |c: Vec3, v: Vec3| (c.x * v.x + c.y * v.y) + c.z * v.z;
    let (local_origin, local_direction, reach, dist_coeff) = if identity {
        let [c0, c1, c2] = columns;
        let local = |c: Vec3| dot3(c, origin) - dot3(c, p);
        let local_origin = v3(local(c0), local(c1), local(c2));
        (local_origin, v3(dot3(c0, direction), dot3(c1, direction), dot3(c2, direction)), max_distance, None)
    } else {
        let o = m33(origin);
        let local_origin = v3(o.x + mt.x, o.y + mt.y, o.z + mt.z);
        let d = m33(direction);
        // `PxVec3::normalize` divides by a reciprocal: `f = 1.0f/m; x *= f; ...`, not three divides.
        let magnitude = (d.x * d.x + d.y * d.y + d.z * d.z).sqrt();
        if magnitude <= 0.0 {
            return None;
        }
        let f = 1.0f32 / magnitude;
        (local_origin, v3(d.x * f, d.y * f, d.z * f), max_distance * magnitude, Some(1.0f32 / magnitude))
    };
    let max_local = if dist_coeff.is_some() { reach + 1e-3 } else { reach };

    let enlarge = if arith == Arith::GeomEps { geom_epsilon(object) } else { 0.0 };
    let mut best: Option<(f32, Vec3, usize)> = None;
    let visits = tris.map_or(object.indices.len() / 3, <[u32]>::len);
    for k in 0..visits {
        let ordinal = tris.map_or(k, |subset| subset[k] as usize);
        let triangle_indices = &object.indices[ordinal * 3..ordinal * 3 + 3];
        let abc = [
            object.vertices[triangle_indices[0] as usize],
            object.vertices[triangle_indices[1] as usize],
            object.vertices[triangle_indices[2] as usize],
        ];
        let hit = match arith {
            Arith::GeomEps => bv4_triangle(local_origin, local_direction, abc, enlarge),
            _ => triangle_physx_with(local_origin, local_direction, abc[0], abc[1], abc[2], arith, enlarge)
                .map(|(t, u, v)| (t, impact(u, v, abc))),
        };
        if let Some((t, at)) = hit {
            // BV4's leaf test: `StabbedFace.mDistance < mStabbedFace.mDistance`, seeded with the reach.
            if t >= 0.0 && t < max_local && best.is_none_or(|(prev, ..)| t < prev) {
                best = Some((t, at, ordinal));
            }
        }
    }

    // A closest hit at distance 0 — the ray starting exactly on a face — is reported as no hit at all,
    // not skipped for the next face down; see `capture_identity_spellings`.
    if best.is_some_and(|(t, ..)| t == 0.0) {
        return None;
    }

    best.map(|(t, impact, triangle)| {
        let point = if identity {
            // `multiply3x3V_Aligned(LocalPt, world) + column3` — the matrix's columns, not `q.rotate`.
            let [c0, c1, c2] = columns;
            let row = |a: f32, b: f32, c: f32, o: f32| ((a * impact.x + b * impact.y) + c * impact.z) + o;
            v3(row(c0.x, c1.x, c2.x, p.x), row(c0.y, c1.y, c2.y, p.y), row(c0.z, c1.z, c2.z, p.z))
        } else {
            // `mScale->transform` is componentwise for an axis-aligned `PxMeshScale`, then
            // `mPose->transform` rotates and translates.
            let r = rotate(q, v3(impact.x * scale.x, impact.y * scale.y, impact.z * scale.z));
            v3(r.x + p.x, r.y + p.y, r.z + p.z)
        };
        Hit { distance: dist_coeff.map_or(t, |c| t * c), point, triangle, local: t, reach }
    })
}
