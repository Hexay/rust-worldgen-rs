//! A baked `ProceduralObject` on a spawned prefab, as the world collider `Process` queries: the pose
//! PhysX is handed, the triangles, and `Collider.bounds`. Shared by the height and water halves so the
//! two cannot spell the collider differently.

use crate::formats::bake::height_maps::{self, Collider, Level, Library};
use crate::unity::matrix::Matrix4x4;
use crate::unity::physx::convex::{self, Hull};
use crate::unity::gjk::Bounds;
use crate::unity::physx::{self, raycast, Object};
use crate::unity::quat::Quat;
use crate::unity::{v3, Vec3};

/// The spawn's placement as `World.AddPrefab` composed it, and its root `Transform`.
pub(crate) struct Spawn {
    pub(crate) placement: Matrix4x4,
    pub(crate) root: Level,
}

impl Spawn {
    /// Euler degrees, because that is what the `.map` carries and what `Added` stores — see
    /// `addprefab::Added::euler`.
    pub(crate) fn of(spawn: &crate::formats::addprefab::Added) -> Spawn {
        Spawn {
            placement: Matrix4x4::trs(spawn.position, Quat::euler(spawn.euler.x, spawn.euler.y, spawn.euler.z), spawn.scale),
            root: spawn.transform_root(),
        }
    }
}

/// One object placed: the collider with `bounds` set to `Collider.bounds`, the local box it came from,
/// the composed matrix rows and the prefab chain.
pub(crate) struct Placed {
    pub(crate) collider: Object,
    pub(crate) lo: Vec3,
    pub(crate) hi: Vec3,
    pub(crate) rows: [[f32; 4]; 4],
    pub(crate) levels: Vec<Level>,
    /// A convex collider's cooked hull, which the raycast must use instead of `collider`'s triangles.
    pub(crate) hull: Option<Hull>,
}

/// `object` under `spawn`. `None` for a collider with no geometry, which no ray can hit.
///
/// The pose is composed, not decomposed out of the matrix. PhysX is handed
/// `Transform.position`/`.rotation`/`.lossyScale`, which accumulate up the hierarchy; taking them off
/// the matrix instead scores measurably worse against the capture.
pub(crate) fn place(library: &Library, spawn: &Spawn, object: &height_maps::Object) -> Option<Placed> {
    let levels = object.levels();
    let world = crate::unity::matrix::multiply(&spawn.placement, &object.local);
    let (lo, hi) = library.local_box(&object.collider);
    let (vertices, indices) = geometry(library, &object.collider);
    let root = spawn.root;
    let mut collider = Object {
        index: -1,
        name: object.name.clone(),
        collider: physx::Collider::Mesh,
        // `Transform.position` walked up the hierarchy — not the matrix's translation, which differs
        // on deep hierarchies (up to ~1e-4 m).
        position: height_maps::world_position(root, &levels),
        rotation: height_maps::world_rotation(root, &levels),
        // The engine's own `lossyScale`, signed on a mirrored axis, not column magnitudes; its bits
        // also pick PhysX's raycast path. See `crate::unity::lossyscale`.
        scale: height_maps::lossy_scale(root, &levels),
        // Capture-only diagnostics — a generated world has no `procobj-scales.bin` to read them from,
        // and nothing on the stage path consults them.
        exact_scale: None,
        local_to_world: world.m,
        world_to_local: world.inverse().m,
        bounds: (lo, hi),
        bounds_size: Vec3::default(),
        vertices,
        indices,
    };
    let hull = match object.collider {
        Collider::Convex(at) => library.meshes[at].hull.clone(),
        _ => None,
    };
    let bounds = match &hull {
        Some(hull) => {
            let (min, max) = convex::tight_bounds(hull, &collider, collider.scale)?;
            Bounds::from_min_max(min, max)
        }
        None => collider_bounds(&collider)?,
    };
    set_bounds(&mut collider, bounds);
    Some(Placed { collider, lo, hi, rows: world.m, levels, hull })
}

/// `Collider.Raycast` for a placed object: the cooked hull's planes for a convex collider, else the
/// triangles under `mode`.
pub(crate) fn cast(collider: &Object, hull: Option<&Hull>, origin: Vec3, max_distance: f32, mode: raycast::Mode) -> Option<f32> {
    let down = v3(0.0, -1.0, 0.0);
    match hull {
        Some(hull) => convex::cast(hull, collider, origin, down, max_distance, collider.scale),
        None => raycast::cast_mode(collider, origin, down, max_distance, collider.scale, mode, None),
    }
}

/// `Collider.bounds` as the game reads it: PhysX's `Gu::computeBounds` over the cooked geometry's own
/// vertex box (not `m_LocalAABB`'s corners through the matrix), handed back as Unity's centre/extents
/// `Bounds`. Its `.min`/`.max` round a second time; `bounds.max.y` is every ray's origin, so its last
/// bit decides whether a ray starts exactly on a flat top face.
pub(crate) fn collider_bounds(collider: &Object) -> Option<Bounds> {
    let (lo, hi) = collider.local_box()?;
    let (min, max) = raycast::physx_bounds(collider.position, collider.rotation, collider.scale, lo, hi);
    Some(Bounds::from_min_max(min, max))
}

/// Stores `bounds` as the `.min`/`.max`/`.size` the stages read.
pub(crate) fn set_bounds(collider: &mut Object, bounds: Bounds) {
    collider.bounds = (bounds.min(), bounds.max());
    collider.bounds_size = bounds.size();
}

/// The collider's triangles. A `BoxCollider` has none in the artefact and is built here.
fn geometry(library: &Library, collider: &Collider) -> (Vec<Vec3>, Vec<u32>) {
    match collider {
        Collider::Mesh(at) | Collider::Convex(at) => (library.meshes[*at].vertices.clone(), library.meshes[*at].indices.clone()),
        Collider::Box { .. } => {
            let (lo, hi) = library.local_box(collider);
            box_mesh(lo, hi)
        }
        // No PhysX shape, so no triangle can be hit and the object writes nothing.
        Collider::Empty => (Vec::new(), Vec::new()),
    }
}

/// Six quads over the box's eight corners, wound so every triangle faces outward.
///
/// PhysX queries a `BoxCollider` analytically rather than as triangles, so this is a stand-in and
/// not a transcription; box colliders under `AddToHeightMap` are unscored against any capture.
fn box_mesh(lo: Vec3, hi: Vec3) -> (Vec<Vec3>, Vec<u32>) {
    let corner = |i: usize| {
        v3(
            if i & 1 == 0 { lo.x } else { hi.x },
            if i & 2 == 0 { lo.y } else { hi.y },
            if i & 4 == 0 { lo.z } else { hi.z },
        )
    };
    let vertices: Vec<Vec3> = (0..8).map(corner).collect();
    // Each face as two triangles, by corner index.
    #[rustfmt::skip]
    let indices: Vec<u32> = vec![
        0, 2, 1,  1, 2, 3, // -z
        4, 5, 6,  5, 7, 6, // +z
        0, 1, 4,  1, 5, 4, // -y
        2, 6, 3,  3, 6, 7, // +y
        0, 4, 2,  2, 4, 6, // -x
        1, 3, 5,  3, 7, 5, // +x
    ];
    (vertices, indices)
}
