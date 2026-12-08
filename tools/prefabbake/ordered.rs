//! The ordered, compose-from-root walk: `DungeonVolume`, `DungeonGridLink` and `TerrainPathConnect`.
//!
//! Three component families share this traversal because they share its two properties, and
//! [`crate::walk`] — the `EnvironmentVolume` one — has only one of them.
//!
//! **Unity's traversal order.** `GetComponentInChildren<T>()` returns the FIRST match, and
//! `GetComponentsInChildren` returns them in order, which `runfile::Entrance::path_connects` relies
//! on because the stage filters the list at the call site. Unity searches a GameObject's own
//! components in `m_Component` order, then recurses into children in sibling index order.
//! [`crate::walk`] pushes children onto a LIFO stack and so visits siblings reversed — harmless when
//! collecting a set nothing orders, wrong here.
//!
//! **Composition, where the consumer wants it.** The two are not the same and the difference is not
//! cosmetic:
//!
//! - `DungeonVolume.GetBounds` composes the volume's OWN transform, one level, against the
//!   placement, so what is owed is `localPosition`/`localRotation` as authored.
//! - `TerrainPathConnect` is read as `transform.position` — a WORLD position — so what is owed is the
//!   chain composed from the prefab root, which the placement then completes. PORT-STATUS §D.1 records
//!   the 1-2 ulp cost of composing rather than reading a dumped world position.
//!
//! Both are available at every node, so the walk records each where it is wanted rather than picking.
//!
//! # Include-inactive differs per family, and it is not a detail
//!
//! `DungeonDump.cs` reads the dungeon components with `GetComponentInChildren<T>()` — inactive
//! skipped (`:325`) — and the path connects with
//! `GetComponentsInChildren(typeof(TerrainPathConnect), true)` — inactive **included** (`:169`,
//! `:303`). So an inactive subtree must still be walked for connects while being invisible to the
//! other two. That is why this gates the dungeon matches on `active` instead of pruning the subtree:
//! pruning would silently drop connects the game does see.

use rustmap_assets::object::{self, Value};
use rustmap_assets::serialized::SerializedFile;
use rustmap_assets::transform;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;

use crate::{
    base, xyz, CLASS_BOXCOLLIDER, CLASS_GAMEOBJECT, CLASS_MESHCOLLIDER, CLASS_MONOBEHAVIOUR,
    CLASS_TRANSFORM,
};

pub struct Socket {
    position: [f32; 3],
    rotation: [f32; 4],
}

#[derive(Clone)]
pub struct Volume {
    go_name: String,
    /// `bounds.center` and `bounds.size`. **`size` is twice the serialized `m_Extent`** — Unity
    /// stores a `Bounds` as centre and half-extent, and `Bounds.size` is the doubled value the dump
    /// records. Writing the extent here is a uniform factor-of-two error that reads as a scale bug
    /// rather than a units one.
    center: [f32; 3],
    size: [f32; 3],
    local_position: [f32; 3],
    local_rotation: [f32; 4],
}

pub struct Link {
    go_name: String,
    up_type: i64,
    down_type: i64,
    priority: i64,
    rotation: i64,
    /// Both are `Transform` references and both are nullable in the dump's `GridLinkOf`. A missing
    /// socket stays `None` and renders as JSON `null`: a zero pose is a plausible-looking value that
    /// would not announce itself downstream.
    up_socket: Option<Socket>,
    down_socket: Option<Socket>,
}

/// One `TerrainPathConnect`, composed from the prefab root so the port applies one placement.
pub struct Connect {
    go_name: String,
    /// `InfrastructureType`. Kept as the raw value and filtered at the call site, because the stage
    /// compares it against its own `ConnectionType` field and `tunnelConnects` — the dump's
    /// pre-filtered list — hard-codes one type.
    type_value: i64,
    local: [f32; 16],
    /// Index into [`Parts::grid_infos`] of the nearest `DungeonGridInfo` at or above this connect,
    /// or `None` when it sits outside every entrance.
    ///
    /// Recorded here because it **cannot be recovered downstream**: composing the hierarchy into a
    /// matrix is exactly what discards the parent chain, so a consumer holding only the matrices
    /// cannot tell which entrance owns a connect. A prefab with two entrances would hand each of
    /// them both, inventing a connection rather than dropping one.
    anchor: Option<usize>,
    /// The same, for [`Parts::base_infos`]. `GenerateDungeonBase` reads its entrance's connects as
    /// a filter and a counter, and they hang off a `DungeonBaseInfo` rather than a
    /// `DungeonGridInfo` — a different subtree, so a separate index.
    base_anchor: Option<usize>,
    /// Index into [`Parts::monuments`] of the nearest non-root `MonumentInfo` at or above this
    /// connect. See [`ChildMonument`].
    monument: Option<usize>,
    /// The levels `local` flattens, as on [`GridInfo::chain`]: `transform.position` of a connect
    /// under `intersection-bb*`'s rotated parents differs from `local`'s decomposition by an ulp.
    chain: Vec<[f32; 10]>,
}

/// A `MonumentInfo` BELOW the prefab root.
///
/// `MonumentInfo.Awake` registers itself in `TerrainMeta.Path.Monuments`, so a child carrying one
/// becomes a monument of its own the moment its prefab is instantiated — with no asset path, since
/// nothing spawned it by name. `intersection-b3-n`/`-b4-n` each carry a
/// `train_tunnel_double_entrance`, and at 4500/1337 it anchors the third rail. The layout stages
/// read its connects as `GetComponentsInChildren<TerrainPathConnect>(true)` from this object, hence
/// the subtree anchor on [`Connect::monument`]. Root monuments are left to the rule dumps.
pub struct ChildMonument {
    go_name: String,
    local: [f32; 16],
    type_value: i64,
    center: [f32; 3],
    /// `Bounds.size` — doubled from the serialized `m_Extent`, as for [`Volume`].
    size: [f32; 3],
}

/// A `DungeonGridBlocker` (27148878+). `GenerateDungeonGrid` closes every grid cell its
/// `GetBounds()` OBB touches in 2D; the consumer walks `chain` from the placed root for the
/// transform's position, rotation and lossy scale.
pub struct GridBlocker {
    go_name: String,
    chain: Vec<[f32; 10]>,
    center: [f32; 3],
    /// `Bounds.size`, doubled from the serialized `m_Extent`.
    size: [f32; 3],
}

/// A `DungeonGridInfo`, which is what `dungeon.json` calls an entrance.
///
/// It anchors the connects. The dump takes `pathConnects` from
/// `entrance.GetComponentsInChildren(...)` where `entrance` is this component, so the connects that
/// belong to an entrance are the ones in *its* subtree — not every connect in the prefab.
/// `ferry_terminal_1` carries two `tunnel-node` connects and the entrance owns one.
///
/// No inversion is needed to use it: this and [`Connect::local`] are both composed from the same
/// prefab root, so `placement ∘ local` gives a world position for either.
pub struct GridInfo {
    go_name: String,
    local: [f32; 16],
    /// The levels `local` flattens; worldgen walks them as Unity does — see dungeonlib.
    chain: Vec<[f32; 10]>,
}

/// One `DungeonBaseSocket` under a [`BaseLink`].
pub struct BaseSocket {
    go_name: String,
    type_value: i64,
    male: bool,
    female: bool,
    /// Verbatim, parent-relative. **For a nested socket this is not link-relative, and the game uses
    /// it as though it were** — `DungeonDump.cs:470` records the same quirk and dumps the
    /// link-relative spelling *beside* it rather than instead of it. Both are preserved here for the
    /// same reason: the faithful port has to reproduce the bug, not the intent.
    local_position: [f32; 3],
    local_rotation: [f32; 4],
    /// `socket.transform.parent != link.transform`, which is what makes the field above a quirk
    /// rather than a definition.
    nested: bool,
    /// Composed from the prefab root. The consumer derives the link-relative position and the
    /// socket's `forward` from this and the link's own matrix, so this tool needs no matrix inverse.
    local: [f32; 16],
    /// The levels `local` flattens, as on [`GridInfo::chain`].
    chain: Vec<[f32; 10]>,
}

pub struct BaseLink {
    go_name: String,
    type_value: i64,
    cost: i64,
    max_floor: i64,
    max_count_local: i64,
    max_count_global: i64,
    /// An `int`, not a string — the dump writes it through a `Dictionary<string, object>`, which
    /// makes it look like one.
    max_count_identifier: i64,
    local: [f32; 16],
    /// The `DungeonBaseInfo` this link sits under, if any. An entrance's link is the one in *its*
    /// subtree; the rest belong to segment prefabs in the link folder and carry `None`, which is the
    /// discriminator between the two populations.
    base_anchor: Option<usize>,
    pub sockets: Vec<BaseSocket>,
    volumes: Vec<Volume>,
}

/// One `AddToAlphaMap` on a placed prefab — the other `ProceduralObject` that reaches the `.map`.
///
/// Unlike [`HeightMap`] it owes no geometry: the stage builds an OBB from the GameObject's world
/// transform and the component's own serialized `bounds`, and zeroes every alpha cell under it.
pub struct AlphaMap {
    go_name: String,
    local: [f32; 16],
    center: [f32; 3],
    /// **`Bounds.size`, already doubled from the serialized `m_Extent`** — the OBB constructor takes
    /// a size, and writing the extent here is a uniform factor of two that reads as a scale bug.
    size: [f32; 3],
}

/// A transform chain carried as BOTH a matrix and the pose it decomposes to.
///
/// The matrix alone is not enough for the raycast. PhysX holds a `PxTransform` plus a `PxMeshScale`,
/// not a matrix, and Unity fills them from `Transform.position`/`.rotation`/`.lossyScale` — which
/// accumulate up the hierarchy as a quaternion product and a componentwise scale product, never as a
/// decomposition of the composed matrix. Rebuilding the pose from the matrix instead is measurably
/// wrong: `skew+unity`, which does exactly that, scores 78.61% against `skew`'s 98.88% on the same
/// twenty objects. So the chain is accumulated in the form PhysX is handed, alongside the matrix the
/// bounds still need.
#[derive(Clone, Copy)]
pub struct Pose {
    pub matrix: [f32; 16],
    pub position: [f32; 3],
    pub rotation: [f32; 4],
    pub scale: [f32; 3],
}

impl Pose {
    pub const IDENTITY: Pose = Pose {
        matrix: transform::IDENTITY,
        position: [0.0; 3],
        rotation: [0.0, 0.0, 0.0, 1.0],
        scale: [1.0, 1.0, 1.0],
    };

    /// One level down: `parent ∘ local`, as a matrix AND as the pose, which are not the same
    /// arithmetic.
    ///
    /// The pose side is `Transform`'s own accumulation — `parent.position + parent.rotation *
    /// Scale(parent.lossyScale, localPosition)`, a rotate-and-add per level in `f32`. The matrix
    /// side is a 4x4 product. They agree in exact arithmetic and round differently, and it is the
    /// pose that PhysX is handed.
    fn compose(&self, p: [f32; 3], q: [f32; 4], s: [f32; 3]) -> Pose {
        let scaled = [self.scale[0] * p[0], self.scale[1] * p[1], self.scale[2] * p[2]];
        let turned = rotate_native(self.rotation, scaled);
        Pose {
            matrix: transform::multiply(&self.matrix, &transform::trs(p, q, s)),
            position: [
                self.position[0] + turned[0],
                self.position[1] + turned[1],
                self.position[2] + turned[2],
            ],
            rotation: quat_multiply(self.rotation, q),
            scale: [self.scale[0] * s[0], self.scale[1] * s[1], self.scale[2] * s[2]],
        }
    }
}

/// `RotateVectorByQuat` — the engine's C++ spelling, rounding per operation. The managed
/// `Quaternion * Vector3` operator evaluates wide; a `Transform` hierarchy is not managed code.
fn rotate_native(q: [f32; 4], v: [f32; 3]) -> [f32; 3] {
    let [x, y, z, w] = q;
    let (nx, ny, nz) = (x * 2.0, y * 2.0, z * 2.0);
    let (xx, yy, zz) = (x * nx, y * ny, z * nz);
    let (xy, xz, yz) = (x * ny, x * nz, y * nz);
    let (wx, wy, wz) = (w * nx, w * ny, w * nz);
    [
        (1.0 - (yy + zz)) * v[0] + (xy - wz) * v[1] + (xz + wy) * v[2],
        (xy + wz) * v[0] + (1.0 - (xx + zz)) * v[1] + (yz - wx) * v[2],
        (xz - wy) * v[0] + (yz + wx) * v[1] + (1.0 - (xx + yy)) * v[2],
    ]
}

/// `Quaternion.operator*` — `parent * local`, in Unity's operand order.
fn quat_multiply(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    let ([ax, ay, az, aw], [bx, by, bz, bw]) = (a, b);
    [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by + ay * bw + az * bx - ax * bz,
        aw * bz + az * bw + ax * by - ay * bx,
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}

/// One `AddToHeightMap` on a placed prefab, which `ProcessProceduralObjects` runs at order 172.
///
/// `local` is composed from the prefab root, so the port applies one placement and has the world
/// matrix `Apply` queries through. `Collider.bounds` is the AABB of the eight corners of the mesh's
/// local AABB through it — measured to one ulp against the capture, see
/// `worldgen::procobj::actor_bounds`.
///
/// `rotation`/`scale` are the same chain as the pose PhysX is handed, and the raycast needs them
/// rather than the matrix — see [`Pose`].
pub struct HeightMap {
    go_name: String,
    local: [f32; 16],
    position: [f32; 3],
    rotation: [f32; 4],
    scale: [f32; 3],
    /// Every level below the root, top-down, as `m_LocalRotation`, `m_LocalScale`, `m_LocalPosition`.
    /// Unity folds a placement into these one level at a time, for `Transform.rotation`,
    /// `.lossyScale` and `.position`, and f32 does not reassociate, so the pre-composed pose cannot
    /// stand in for them.
    chain: Vec<[f32; 10]>,
    collider: Option<HeightCollider>,
    /// `Some` for an `AddToWaterMap`, which the same stage runs over the same pose and collider.
    water: Option<WaterMap>,
    /// Position in this walk across BOTH lists — the `Awake` registration order the stage runs in,
    /// which decides what ground a water object sees under its own prefab's height objects.
    order: usize,
}

/// What `AddToWaterMap.Process` reads beyond the collider: its own `automaticallyAddTerrainTopology`
/// and `GetComponent<WaterBody>()` on the same GameObject, whose `Type` picks the topology mask and
/// gates the Lake write. `body` is the raw `WaterBodyType` integer, `None` with no `WaterBody`.
#[derive(Clone)]
pub struct WaterMap {
    auto_topology: bool,
    body: Option<i64>,
}

/// The shape `GetComponent<Collider>()` returns on the same GameObject.
///
/// A `BoxCollider` needs no vertices: `Apply` raycasts it like anything else, but the geometry is
/// six quads the port can build from `m_Center`/`m_Size`. A `MeshCollider` owes both the AABB (for
/// the cell rectangle) and the triangles (for the raycast), and only the AABB is resolvable without
/// `--content`.
#[derive(Clone)]
pub enum HeightCollider {
    Box { center: [f32; 3], size: [f32; 3] },
    Mesh {
        /// `(file the reference points into, path id)` — an id alone resolves against the wrong file
        /// and silently returns some other mesh.
        mesh: Option<(String, i64)>,
        aabb: Option<([f32; 3], [f32; 3])>,
        vertices: Vec<[f32; 3]>,
        indices: Vec<u32>,
        /// `m_Convex` — PhysX cooks a hull and raycasts it by GJK, not per triangle.
        convex: bool,
    },
}

/// One `TerrainFootprint`, the `PrefabAttribute` build 288 added to all five placers.
///
/// `position`/`rotation` are the attribute's `worldPosition`/`worldRotation`, which `PreProcess`
/// records off `transform.position`/`.rotation` while the prefab sits at the origin — so the
/// composed-from-root pose is exactly that pair. `EnsureRootRing` then reads them as the offset the
/// ring hangs off, and a placement is applied on top of that, so writing a scene-layout position
/// here would move every ring by up to the scene's own offset.
pub struct Footprint {
    go_name: String,
    position: [f32; 3],
    rotation: [f32; 4],
    ring: Vec<[f32; 3]>,
    center: [f32; 3],
    run_starts: Vec<i64>,
    run_closed: Vec<bool>,
    fill_offset: f32,
    max_fill: f32,
    reject_above_gap: f32,
    rim_width: f32,
    feather: f32,
    opacity: f32,
    fill_interior: bool,
    max_tilt_degrees: f32,
}

/// An active `PreventBuildingMonumentTag` and the collider `TryGetVolume` reads — the FIRST
/// `Collider` on its GameObject, which is `GetComponent<Collider>()`.
pub struct PreventBuilding {
    go_name: String,
    local: [f32; 16],
    collider: PreventCollider,
}

/// A primitive is rendered straight to JSON. A mesh waits for [`fill_mesh`]: `TryGetVolume` falls
/// back to `Collider.bounds`, the mesh's `m_LocalAABB` corners through `localToWorld`.
pub enum PreventCollider {
    Json(String),
    Mesh { mesh: Option<(String, i64)>, aabb: Option<([f32; 3], [f32; 3])> },
}

impl PreventCollider {
    fn render(&self) -> String {
        match self {
            PreventCollider::Json(json) => json.clone(),
            PreventCollider::Mesh { aabb: Some((center, extent)), .. } => {
                format!("{{\"kind\":\"mesh\",\"center\":{center:?},\"extent\":{extent:?}}}")
            }
            PreventCollider::Mesh { aabb: None, .. } => "{\"kind\":\"mesh\"}".into(),
        }
    }
}

#[derive(Default)]
pub struct Parts {
    pub volume: Option<Volume>,
    pub link: Option<Link>,
    pub connects: Vec<Connect>,
    pub grid_infos: Vec<GridInfo>,
    /// `DungeonBaseInfo` — the `GenerateDungeonBase` entrance anchor, the base-side counterpart of
    /// [`Parts::grid_infos`]. Four exist in `assetscenes.bundle`.
    pub base_infos: Vec<GridInfo>,
    pub monuments: Vec<ChildMonument>,
    pub blockers: Vec<GridBlocker>,
    pub prevent: Vec<PreventBuilding>,
    pub base_links: Vec<BaseLink>,
    pub height_maps: Vec<HeightMap>,
    /// `AddToWaterMap`s, each with [`HeightMap::water`] set.
    pub water_maps: Vec<HeightMap>,
    pub alpha_maps: Vec<AlphaMap>,
    pub footprints: Vec<Footprint>,
}

impl Parts {
    pub fn has_dungeon(&self) -> bool {
        self.volume.is_some() || self.link.is_some()
    }
}

/// A serialized `bool`, which Unity stores as an integer.
///
/// **Absent reads as `true`**, because `Male` and `Female` are both `= true` in the component. A
/// `unwrap_or(false)` here would close every socket and the assembler would place nothing while
/// reporting a clean run.
fn flag(cv: &Value, key: &str) -> bool {
    cv.get(key).and_then(Value::as_i64).map(|v| v != 0).unwrap_or(true)
}

/// The `Transform` a socket reference points at, in its own local space.
///
/// An external reference (`file_id != 0`) is left unresolved rather than guessed — the same rule the
/// env-volume walk applies to a mesh it cannot reach.
fn socket(
    file: &mut File,
    sf: &SerializedFile,
    by_id: &BTreeMap<i64, usize>,
    field: Option<&Value>,
) -> Option<Socket> {
    let reference = field.and_then(Value::as_asset_ref)?;
    if reference.file_id != 0 || reference.path_id == 0 {
        return None;
    }
    let at = by_id.get(&reference.path_id)?;
    let object = sf.objects.get(*at)?;
    let v = object::read(file, sf.nodes(object), object.start, object.size, sf.base).ok()?;
    Some(Socket {
        position: xyz(v.get("m_LocalPosition")),
        rotation: transform::xyzw(v.get("m_LocalRotation")),
    })
}

pub fn walk(
    file: &mut File,
    sf: &SerializedFile,
    by_id: &BTreeMap<i64, usize>,
    names: &BTreeMap<(String, i64), String>,
    node: &str,
    root: i64,
) -> Parts {
    let mut parts = Parts::default();
    // `(id, inherited pose, ancestors active, owning DungeonGridInfo, owning DungeonBaseLink and
    // its GameObject id, parent GameObject id)`. The last two exist for `DungeonBaseSocket`: a
    // socket belongs to the nearest link above it, and `nested` is whether its parent is that link's
    // own object — neither is recoverable once the hierarchy is composed into a matrix.
    let mut stack = vec![(root, Pose::IDENTITY, true, None, None, None, 0i64)];
    let mut seen = BTreeSet::new();
    let mut chains: BTreeMap<i64, Vec<[f32; 10]>> = BTreeMap::new();
    let mut monument_of: BTreeMap<i64, Option<usize>> = BTreeMap::new();

    while let Some((
        id,
        inherited_pose,
        ancestors_active,
        inherited_anchor,
        inherited_base_anchor,
        inherited_link,
        parent_id,
    )) = stack.pop()
    {
        if !seen.insert(id) {
            continue;
        }
        let Some(go) = by_id.get(&id).and_then(|i| sf.objects.get(*i)) else { continue };
        if go.class_id != CLASS_GAMEOBJECT {
            continue;
        }
        let Ok(v) = object::read(file, sf.nodes(go), go.start, go.size, sf.base) else { continue };
        // Root-exempt for the reason the env-volume walk records: an asset scene stores its prefabs
        // inactive and `World.AddPrefab` activates the root when it instantiates one, so the root's
        // authored flag describes the asset rather than the placed instance.
        let active = id == root
            || (ancestors_active && v.get("m_IsActive").and_then(Value::as_i64).unwrap_or(0) != 0);
        let go_name = v.get("m_Name").and_then(Value::as_str).unwrap_or_default().to_string();
        let components: Vec<i64> = v
            .get("m_Component")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|c| c.path("component").and_then(Value::as_pptr)).collect())
            .unwrap_or_default();

        let mut here_pose = inherited_pose;
        let mut local_position = [0.0; 3];
        let mut local_rotation = [0.0, 0.0, 0.0, 1.0];
        let mut local_scale = [1.0; 3];
        let mut children: Vec<i64> = Vec::new();
        for cid in &components {
            let Some(c) = by_id.get(cid).and_then(|i| sf.objects.get(*i)) else { continue };
            if c.class_id != CLASS_TRANSFORM {
                continue;
            }
            let Ok(cv) = object::read(file, sf.nodes(c), c.start, c.size, sf.base) else { continue };
            local_position = xyz(cv.get("m_LocalPosition"));
            local_rotation = transform::xyzw(cv.get("m_LocalRotation"));
            local_scale = xyz(cv.get("m_LocalScale"));
            // The prefab root's own Transform is skipped for the reason `crate::walk` documents:
            // these are asset SCENES, so a root sits wherever the scene lays it out, and composing
            // that in makes every "local" carry a scene placement.
            here_pose = if id == root {
                inherited_pose
            } else {
                inherited_pose.compose(
                    local_position,
                    local_rotation,
                    xyz(cv.get("m_LocalScale")),
                )
            };
            for child in cv.get("m_Children").and_then(Value::as_array).unwrap_or(&[]) {
                let Some(t) = child.as_pptr() else { continue };
                let Some(tobj) = by_id.get(&t).and_then(|i| sf.objects.get(*i)) else { continue };
                let Ok(tv) = object::read(file, sf.nodes(tobj), tobj.start, tobj.size, sf.base)
                else {
                    continue;
                };
                if let Some(child_go) = tv.get("m_GameObject").and_then(Value::as_pptr) {
                    children.push(child_go);
                }
            }
        }
        let here = here_pose.matrix;
        let chain_here = if id == root {
            Vec::new()
        } else {
            let mut chain = chains.get(&parent_id).cloned().unwrap_or_default();
            let [x, y, z, w] = local_rotation;
            let [sx, sy, sz] = local_scale;
            let [px, py, pz] = local_position;
            chain.push([x, y, z, w, sx, sy, sz, px, py, pz]);
            chain
        };
        chains.insert(id, chain_here.clone());

        // This GameObject's own collider, established before the behaviour loop because
        // `AddToHeightMap` needs it and `m_Component` orders the two arbitrarily. The FIRST collider,
        // as `GetComponent<Collider>()` returns: sewer corners carry a second, mesh-less MeshCollider.
        let mut collider_here: Option<HeightCollider> = None;
        for cid in &components {
            let Some(c) = by_id.get(cid).and_then(|i| sf.objects.get(*i)) else { continue };
            if collider_here.is_some() || c.class_id != CLASS_MESHCOLLIDER && c.class_id != CLASS_BOXCOLLIDER {
                continue;
            }
            let Ok(cv) = object::read(file, sf.nodes(c), c.start, c.size, sf.base) else { continue };
            collider_here = Some(if c.class_id == CLASS_BOXCOLLIDER {
                HeightCollider::Box { center: xyz(cv.get("m_Center")), size: xyz(cv.get("m_Size")) }
            } else {
                let reference = cv.get("m_Mesh").and_then(Value::as_asset_ref);
                HeightCollider::Mesh {
                    mesh: reference.map(|r| {
                        let home = if r.file_id == 0 {
                            node.to_string()
                        } else {
                            sf.externals
                                .get(r.file_id as usize - 1)
                                .map(|e| base(e).to_string())
                                .unwrap_or_default()
                        };
                        (home, r.path_id)
                    }),
                    aabb: None,
                    vertices: Vec::new(),
                    indices: Vec::new(),
                    convex: cv.get("m_Convex").and_then(Value::as_i64).is_some_and(|v| v != 0),
                }
            });
        }

        let mut behaviours: Vec<(String, Value)> = Vec::new();
        for cid in &components {
            let Some(c) = by_id.get(cid).and_then(|i| sf.objects.get(*i)) else { continue };
            if c.class_id != CLASS_MONOBEHAVIOUR {
                continue;
            }
            let Ok(cv) = object::read(file, sf.nodes(c), c.start, c.size, sf.base) else { continue };
            let Some(r) = cv.get("m_Script").and_then(Value::as_asset_ref) else { continue };
            let home = if r.file_id == 0 {
                node.to_string()
            } else {
                sf.externals
                    .get(r.file_id as usize - 1)
                    .map(|e| base(e).to_string())
                    .unwrap_or_default()
            };
            let Some(class) = names.get(&(home, r.path_id)) else { continue };
            behaviours.push((class.clone(), cv));
        }

        // Established before any connect on this GameObject is recorded, because
        // `GetComponentsInChildren` from a `DungeonGridInfo` includes its own object's components —
        // a connect beside an entrance belongs to it regardless of `m_Component` order.
        let anchor_here = if behaviours.iter().any(|(n, _)| n == "DungeonGridInfo") {
            parts.grid_infos.push(GridInfo { go_name: go_name.clone(), local: here, chain: chain_here.clone() });
            Some(parts.grid_infos.len() - 1)
        } else {
            inherited_anchor
        };
        let base_anchor_here = if behaviours.iter().any(|(n, _)| n == "DungeonBaseInfo") {
            parts.base_infos.push(GridInfo { go_name: go_name.clone(), local: here, chain: chain_here.clone() });
            Some(parts.base_infos.len() - 1)
        } else {
            inherited_base_anchor
        };
        // Keyed on the parent id rather than threaded through the stack tuple. Inactive children
        // never run `Awake`, so they register nothing.
        let own_monument = behaviours.iter().find(|(n, _)| n == "MonumentInfo").map(|(_, cv)| cv);
        let monument_here = match own_monument {
            Some(cv) if id != root && active => {
                let bounds = cv.get("Bounds");
                let extent = xyz(bounds.and_then(|b| b.get("m_Extent")));
                parts.monuments.push(ChildMonument {
                    go_name: go_name.clone(),
                    local: here,
                    type_value: cv.get("Type").and_then(Value::as_i64).unwrap_or(0),
                    center: xyz(bounds.and_then(|b| b.get("m_Center"))),
                    size: [extent[0] * 2.0, extent[1] * 2.0, extent[2] * 2.0],
                });
                Some(parts.monuments.len() - 1)
            }
            _ => monument_of.get(&parent_id).copied().flatten(),
        };
        monument_of.insert(id, monument_here);
        // `Awake` registers the tag, so an inactive one never reaches `PreventBuildingMonumentTag.All`.
        if active && behaviours.iter().any(|(n, _)| n == "PreventBuildingMonumentTag") {
            parts.prevent.push(PreventBuilding {
                go_name: go_name.clone(),
                local: here,
                collider: first_collider(file, sf, by_id, node, &components),
            });
        }
        // Established before this object's own sockets are read, for the reason the grid anchor is:
        // `GetComponentsInChildren` from a link includes its own object's components.
        let link_here = match behaviours.iter().find(|(n, _)| n == "DungeonBaseLink") {
            Some((_, cv)) => {
                let int = |k: &str| cv.get(k).and_then(Value::as_i64).unwrap_or(0);
                parts.base_links.push(BaseLink {
                    go_name: go_name.clone(),
                    type_value: int("Type"),
                    cost: int("Cost"),
                    max_floor: int("MaxFloor"),
                    max_count_local: int("MaxCountLocal"),
                    max_count_global: int("MaxCountGlobal"),
                    max_count_identifier: int("MaxCountIdentifier"),
                    local: here,
                    base_anchor: base_anchor_here,
                    sockets: Vec::new(),
                    volumes: Vec::new(),
                });
                Some((parts.base_links.len() - 1, id))
            }
            None => inherited_link,
        };

        for (class, cv) in &behaviours {
            let int = |k: &str| cv.get(k).and_then(Value::as_i64).unwrap_or(0);
            match class.as_str() {
                // Gated on `active`, not pruned: an inactive subtree is invisible to these two and
                // still carries connects the game reads. See this module's header.
                "DungeonVolume" => {
                    let bounds = cv.get("bounds");
                    let extent = xyz(bounds.and_then(|b| b.get("m_Extent")));
                    let volume = Volume {
                        go_name: go_name.clone(),
                        center: xyz(bounds.and_then(|b| b.get("m_Center"))),
                        size: [extent[0] * 2.0, extent[1] * 2.0, extent[2] * 2.0],
                        local_position,
                        local_rotation,
                    };
                    // A volume under a link is that link's, and the same component can be both —
                    // `DungeonBaseLink.Volumes` and the grid's `GetComponentInChildren` are separate
                    // reads of one object graph, so these are two collectors and not a choice.
                    if let Some((index, _)) = link_here {
                        parts.base_links[index].volumes.push(volume.clone());
                    }
                    if active && parts.volume.is_none() {
                        parts.volume = Some(volume);
                    }
                }
                "DungeonGridLink" if active && parts.link.is_none() => {
                    parts.link = Some(Link {
                        go_name: go_name.clone(),
                        up_type: int("UpType"),
                        down_type: int("DownType"),
                        priority: int("Priority"),
                        rotation: int("Rotation"),
                        up_socket: socket(file, sf, by_id, cv.get("UpSocket")),
                        down_socket: socket(file, sf, by_id, cv.get("DownSocket")),
                    });
                }
                "DungeonBaseSocket" => {
                    if let Some((index, link_go)) = link_here {
                        parts.base_links[index].sockets.push(BaseSocket {
                            go_name: go_name.clone(),
                            type_value: int("Type"),
                            // `Male` and `Female` default to true in the component, so a missing
                            // field must read as true — `unwrap_or(false)` would close every socket
                            // and the assembler would place nothing.
                            male: flag(&cv, "Male"),
                            female: flag(&cv, "Female"),
                            local_position,
                            local_rotation,
                            nested: parent_id != link_go,
                            local: here,
                            chain: chain_here.clone(),
                        });
                    }
                }
                // `AddToHeightMap.Apply` does `GetComponent<Collider>()` — this GameObject's own,
                // not a child's — and `ProceduralObject.Awake` only runs for an active one, so an
                // inactive subtree contributes nothing here. The collider is read from `components`
                // below rather than from a second walk.
                // `AddToAlphaMap.Process` reads its OWN serialized `bounds` and its GameObject's
                // world transform — no collider at all. `Bounds` is stored as centre and half
                // extent, and `Bounds.size` is the doubled value the OBB constructor takes.
                "AddToAlphaMap" if active => {
                    let bounds = cv.get("bounds");
                    let extent = xyz(bounds.and_then(|b| b.get("m_Extent")));
                    parts.alpha_maps.push(AlphaMap {
                        go_name: go_name.clone(),
                        local: here,
                        center: xyz(bounds.and_then(|b| b.get("m_Center"))),
                        size: [extent[0] * 2.0, extent[1] * 2.0, extent[2] * 2.0],
                    });
                }
                // `DungeonGridBlocker.Awake` registers it, so only an active one is seen by
                // `GenerateDungeonGrid`; `GetBounds` reads its world transform and serialized `bounds`.
                "DungeonGridBlocker" if active => {
                    let bounds = cv.get("bounds");
                    let extent = xyz(bounds.and_then(|b| b.get("m_Extent")));
                    parts.blockers.push(GridBlocker {
                        go_name: go_name.clone(),
                        chain: chain_here.clone(),
                        center: xyz(bounds.and_then(|b| b.get("m_Center"))),
                        size: [extent[0] * 2.0, extent[1] * 2.0, extent[2] * 2.0],
                    });
                }
                "AddToHeightMap" if active => parts.height_maps.push(HeightMap {
                    go_name: go_name.clone(),
                    local: here,
                    position: here_pose.position,
                    rotation: here_pose.rotation,
                    scale: here_pose.scale,
                    chain: chain_here.clone(),
                    collider: collider_here.clone(),
                    water: None,
                    order: parts.height_maps.len() + parts.water_maps.len(),
                }),
                // The field is a serialized bool, stored as an int; absent is the C# default `false`.
                "AddToWaterMap" if active => parts.water_maps.push(HeightMap {
                    go_name: go_name.clone(),
                    local: here,
                    position: here_pose.position,
                    rotation: here_pose.rotation,
                    scale: here_pose.scale,
                    chain: chain_here.clone(),
                    collider: collider_here.clone(),
                    water: Some(WaterMap {
                        auto_topology: cv
                            .get("automaticallyAddTerrainTopology")
                            .and_then(Value::as_i64)
                            .is_some_and(|v| v != 0),
                        body: behaviours
                            .iter()
                            .find(|(n, _)| n == "WaterBody")
                            .map(|(_, wb)| wb.get("Type").and_then(Value::as_i64).unwrap_or(4)),
                    }),
                    order: parts.height_maps.len() + parts.water_maps.len(),
                }),
                // Not gated on `active`, and not first-match-wins here: `PreProcess` walks with
                // include-inactive, and `Attribute.Find<T>` hands back the FIRST registered — which
                // is this walk's order, so the consumer takes index 0 rather than the bake choosing.
                "TerrainFootprint" => {
                    let float = |k: &str, fallback: f32| {
                        cv.get(k).and_then(Value::as_f64).map(|v| v as f32).unwrap_or(fallback)
                    };
                    parts.footprints.push(Footprint {
                        go_name: go_name.clone(),
                        position: here_pose.position,
                        rotation: here_pose.rotation,
                        ring: match cv.get("Ring") {
                            Some(Value::Array(items)) => {
                                items.iter().map(|v| xyz(Some(v))).collect()
                            }
                            _ => Vec::new(),
                        },
                        center: xyz(cv.get("Center")),
                        run_starts: match cv.get("RunStarts") {
                            Some(Value::Array(items)) => {
                                items.iter().filter_map(Value::as_i64).collect()
                            }
                            _ => Vec::new(),
                        },
                        // A `bool[]` serializes as a byte blob, not an array of Bool — reading it as
                        // an array yields an empty run table, which `GetRun` cannot distinguish from
                        // a genuinely unsegmented ring.
                        run_closed: match cv.get("RunClosed") {
                            Some(Value::Bytes(bytes)) => bytes.iter().map(|b| *b != 0).collect(),
                            Some(Value::Array(items)) => {
                                items.iter().map(|v| v.as_i64().unwrap_or(0) != 0).collect()
                            }
                            _ => Vec::new(),
                        },
                        fill_offset: float("FillOffset", 0.0),
                        max_fill: float("MaxFill", 4.0),
                        reject_above_gap: float("RejectAboveGap", 0.0),
                        rim_width: float("RimWidth", 2.0),
                        feather: float("Feather", 3.0),
                        opacity: float("Opacity", 1.0),
                        fill_interior: cv
                            .get("FillInterior")
                            .and_then(Value::as_i64)
                            .map(|v| v != 0)
                            .unwrap_or(true),
                        max_tilt_degrees: float("MaxTiltDegrees", 35.0),
                    });
                }
                "TerrainPathConnect" => parts.connects.push(Connect {
                    go_name: go_name.clone(),
                    type_value: int("Type"),
                    local: here,
                    anchor: anchor_here,
                    base_anchor: base_anchor_here,
                    monument: monument_here,
                    chain: chain_here.clone(),
                }),
                _ => {}
            }
        }

        // Reversed, so the LIFO stack yields siblings in index order and the traversal is the
        // pre-order one Unity performs. See this module's header.
        for child in children.into_iter().rev() {
            stack.push((child, here_pose, active, anchor_here, base_anchor_here, link_here, id));
        }
    }
    parts
}

fn socket_json(s: &Option<Socket>) -> String {
    match s {
        Some(s) => format!("{{\"position\":{:?},\"rotation\":{:?}}}", s.position, s.rotation),
        None => "null".into(),
    }
}

pub fn render_dungeon(prefabs: &[(String, Parts)]) -> String {
    let mut s = String::from("{\n  \"prefabs\": [\n");
    let rows: Vec<&(String, Parts)> = prefabs.iter().filter(|(_, p)| p.has_dungeon()).collect();
    for (i, (name, parts)) in rows.iter().enumerate() {
        let volume = match &parts.volume {
            Some(v) => format!(
                "{{\"name\":{:?},\"center\":{:?},\"size\":{:?},\"localPosition\":{:?},\
                 \"localRotation\":{:?}}}",
                v.go_name, v.center, v.size, v.local_position, v.local_rotation
            ),
            None => "null".into(),
        };
        let link = match &parts.link {
            Some(l) => format!(
                "{{\"name\":{:?},\"upType\":{},\"downType\":{},\"priority\":{},\"rotation\":{},\
                 \"upSocket\":{},\"downSocket\":{}}}",
                l.go_name,
                l.up_type,
                l.down_type,
                l.priority,
                l.rotation,
                socket_json(&l.up_socket),
                socket_json(&l.down_socket)
            ),
            None => "null".into(),
        };
        s.push_str(&format!(
            "    {{\n      \"name\": {name:?},\n      \"dungeonVolume\": {volume},\n      \
             \"gridLink\": {link}\n    }}{}\n",
            if i + 1 == rows.len() { "" } else { "," }
        ));
    }
    s.push_str("  ]\n}\n");
    s
}

fn volume_json(v: &Volume) -> String {
    format!(
        "{{\"name\":{:?},\"center\":{:?},\"size\":{:?},\"localPosition\":{:?},\"localRotation\":{:?}}}",
        v.go_name, v.center, v.size, v.local_position, v.local_rotation
    )
}

/// `DungeonBaseInfo` anchors and `DungeonBaseLink`s — what `GenerateDungeonBase` needs that a
/// trace-free run has no `dungeon.json` to supply.
pub fn render_base(prefabs: &[(String, Parts)]) -> String {
    let mut s = String::from("{\n  \"prefabs\": [\n");
    let rows: Vec<&(String, Parts)> = prefabs
        .iter()
        .filter(|(_, p)| !p.base_infos.is_empty() || !p.base_links.is_empty())
        .collect();
    for (i, (name, parts)) in rows.iter().enumerate() {
        let entrances = parts
            .base_infos
            .iter()
            .map(|g| {
                let m = g.local.iter().map(|f| format!("{f:?}")).collect::<Vec<_>>().join(", ");
                format!("{{\"name\":{:?},\"local\":[{m}],\"chain\":{:?}}}", g.go_name, g.chain)
            })
            .collect::<Vec<_>>()
            .join(", ");
        s.push_str(&format!(
            "    {{\n      \"name\": {name:?},\n      \"entrances\": [{entrances}],\n      \
             \"links\": [\n"
        ));
        for (j, l) in parts.base_links.iter().enumerate() {
            let m = l.local.iter().map(|f| format!("{f:?}")).collect::<Vec<_>>().join(", ");
            let sockets = l
                .sockets
                .iter()
                .map(|k| {
                    let km = k.local.iter().map(|f| format!("{f:?}")).collect::<Vec<_>>().join(", ");
                    format!(
                        "{{\"name\":{:?},\"type\":{},\"male\":{},\"female\":{},\
                         \"localPosition\":{:?},\"localRotation\":{:?},\"nested\":{},\"local\":[{km}],\"chain\":{:?}}}",
                        k.go_name,
                        k.type_value,
                        k.male,
                        k.female,
                        k.local_position,
                        k.local_rotation,
                        k.nested,
                        k.chain
                    )
                })
                .collect::<Vec<_>>()
                .join(", ");
            let volumes =
                l.volumes.iter().map(volume_json).collect::<Vec<_>>().join(", ");
            s.push_str(&format!(
                "        {{\"name\":{:?},\"type\":{},\"cost\":{},\"maxFloor\":{},\
                 \"maxCountLocal\":{},\"maxCountGlobal\":{},\"maxCountIdentifier\":{},\
                 \"baseAnchor\":{},\"local\":[{m}],\"sockets\":[{sockets}],\"volumes\":[{volumes}]}}{}\n",
                l.go_name,
                l.type_value,
                l.cost,
                l.max_floor,
                l.max_count_local,
                l.max_count_global,
                l.max_count_identifier,
                l.base_anchor.map(|a| a.to_string()).unwrap_or_else(|| "null".into()),
                if j + 1 == parts.base_links.len() { "" } else { "," }
            ));
        }
        s.push_str(&format!("      ]\n    }}{}\n", if i + 1 == rows.len() { "" } else { "," }));
    }
    s.push_str("  ]\n}\n");
    s
}

/// The `AddToHeightMap` library: a mesh table, then one row per prefab that carries one.
///
/// **The geometry is emitted once per distinct mesh, not once per collider.** 969 objects share 44
/// meshes here, and inlining the vertices at each made a 67 MB artefact the port would re-parse in
/// full; the table is the same data at a fifteenth of the size. Keyed on the path id, with a
/// collision across home files refused rather than resolved to whichever came last — an id is unique
/// only within one serialized file.
///
/// A box collider owes no geometry at all: the port builds six quads from `center`/`size`.
pub fn render_height_maps(prefabs: &[(String, Parts)]) -> Result<String, String> {
    let mut table: BTreeMap<i64, (&String, &([f32; 3], [f32; 3]), &Vec<[f32; 3]>, &Vec<u32>)> =
        BTreeMap::new();
    for (_, parts) in prefabs {
        for h in parts.height_maps.iter().chain(&parts.water_maps) {
            let Some(HeightCollider::Mesh {
                mesh: Some((home, id)),
                aabb: Some(aabb),
                vertices,
                indices,
                ..
            }) = &h.collider
            else {
                continue;
            };
            if let Some((seen, ..)) = table.get(id) {
                if *seen != home {
                    return Err(format!(
                        "path id {id} names a mesh in both {seen} and {home}, so the table key is \
                         ambiguous"
                    ));
                }
                continue;
            }
            table.insert(*id, (home, aabb, vertices, indices));
        }
    }

    let mut s = String::from("{\n  \"meshes\": {\n");
    for (at, (id, (_, aabb, vertices, indices))) in table.iter().enumerate() {
        let points = vertices
            .iter()
            .map(|p| format!("[{:?},{:?},{:?}]", p[0], p[1], p[2]))
            .collect::<Vec<_>>()
            .join(",");
        let tris = indices.iter().map(u32::to_string).collect::<Vec<_>>().join(",");
        s.push_str(&format!(
            "    \"{id}\": {{\"aabb\":{{\"center\":{:?},\"extent\":{:?}}},\"vertices\":[{points}],\"indices\":[{tris}]}}{}\n",
            aabb.0,
            aabb.1,
            if at + 1 == table.len() { "" } else { "," }
        ));
    }
    s.push_str("  },\n  \"prefabs\": [\n");

    // Both `ProceduralObject` families in one file: they are the same stage, keyed the same way, and
    // a second env var would let a run carry one and not the other.
    let rows: Vec<&(String, Parts)> = prefabs
        .iter()
        .filter(|(_, p)| !p.height_maps.is_empty() || !p.alpha_maps.is_empty() || !p.water_maps.is_empty())
        .collect();
    for (i, (name, parts)) in rows.iter().enumerate() {
        let alphas = parts
            .alpha_maps
            .iter()
            .map(|a| {
                let m = a.local.iter().map(|f| format!("{f:?}")).collect::<Vec<_>>().join(", ");
                format!(
                    "{{\"name\":{:?},\"local\":[{m}],\"center\":{:?},\"size\":{:?}}}",
                    a.go_name, a.center, a.size
                )
            })
            .collect::<Vec<_>>()
            .join(", ");
        let list = |objects: &[HeightMap]| {
            objects.iter().map(|h| format!("        {}", render_object(h))).collect::<Vec<_>>().join(",\n")
        };
        s.push_str(&format!(
            "    {{\n      \"name\": {name:?},\n      \"alphaObjects\": [{alphas}],\n      \
             \"objects\": [\n{}\n      ],\n      \"waterObjects\": [\n{}\n      ]\n    }}{}\n",
            list(&parts.height_maps),
            list(&parts.water_maps),
            if i + 1 == rows.len() { "" } else { "," }
        ));
    }
    s.push_str("  ]\n}\n");
    Ok(s)
}

/// One height or water object; a water object adds `autoTopology` and `waterBody` (the raw
/// `WaterBodyType`, or null with no `WaterBody` on the GameObject).
fn render_object(h: &HeightMap) -> String {
    let m = h.local.iter().map(|f| format!("{f:?}")).collect::<Vec<_>>().join(", ");
    let collider = match &h.collider {
        None => "null".to_string(),
        Some(HeightCollider::Box { center, size }) => {
            format!("{{\"kind\":\"BoxCollider\",\"center\":{center:?},\"size\":{size:?}}}")
        }
        // The id is a STRING, not a number. A path id is 64-bit and JSON numbers are read as `f64`,
        // which rounded -8329494666756494802 to ...336 and made every mesh reference miss the table
        // — a corruption the reader could only report as an absent mesh. The table keys it as a
        // string for the same reason.
        Some(HeightCollider::Mesh { mesh, aabb, convex, .. }) => format!(
            "{{\"kind\":\"MeshCollider\",\"mesh\":{},\"resolved\":{}{}}}",
            mesh.as_ref().map(|(_, id)| format!("\"{id}\"")).unwrap_or_else(|| "null".into()),
            aabb.is_some(),
            if *convex { ",\"convex\":true" } else { "" }
        ),
    };
    let water = h.water.as_ref().map_or(String::new(), |w| {
        format!(
            ",\"autoTopology\":{},\"waterBody\":{}",
            w.auto_topology,
            w.body.map_or("null".to_string(), |b| b.to_string())
        )
    });
    format!(
        "{{\"name\":{:?},\"local\":[{m}],\"position\":{:?},\"rotation\":{:?},\"scale\":{:?},\
         \"chain\":{:?},\"collider\":{collider}{water},\"order\":{}}}",
        h.go_name, h.position, h.rotation, h.scale, h.chain, h.order
    )
}

/// The `TerrainFootprint` library: one row per prefab that carries one, ring geometry inline.
///
/// Inline rather than a shared table, unlike [`render_height_maps`]: 23 footprints exist in the
/// whole bundle and the widest ring is a few dozen points, so the whole artefact is smaller than one
/// collider mesh.
pub fn render_footprints(prefabs: &[(String, Parts)]) -> String {
    let rows: Vec<&(String, Parts)> =
        prefabs.iter().filter(|(_, p)| !p.footprints.is_empty()).collect();
    let mut s = String::from("{\n  \"prefabs\": [\n");
    for (i, (name, parts)) in rows.iter().enumerate() {
        s.push_str(&format!("    {{\n      \"name\": {name:?},\n      \"footprints\": [\n"));
        for (j, f) in parts.footprints.iter().enumerate() {
            let ring = f
                .ring
                .iter()
                .map(|p| format!("[{:?},{:?},{:?}]", p[0], p[1], p[2]))
                .collect::<Vec<_>>()
                .join(",");
            let starts = f.run_starts.iter().map(i64::to_string).collect::<Vec<_>>().join(",");
            let closed =
                f.run_closed.iter().map(|b| b.to_string()).collect::<Vec<_>>().join(",");
            s.push_str(&format!(
                "        {{\"name\":{:?},\"position\":{:?},\"rotation\":{:?},\"ring\":[{ring}],\
                 \"center\":{:?},\"runStarts\":[{starts}],\"runClosed\":[{closed}],\
                 \"fillOffset\":{:?},\"maxFill\":{:?},\"rejectAboveGap\":{:?},\"rimWidth\":{:?},\
                 \"feather\":{:?},\"opacity\":{:?},\"fillInterior\":{},\"maxTiltDegrees\":{:?}}}{}\n",
                f.go_name,
                f.position,
                f.rotation,
                f.center,
                f.fill_offset,
                f.max_fill,
                f.reject_above_gap,
                f.rim_width,
                f.feather,
                f.opacity,
                f.fill_interior,
                f.max_tilt_degrees,
                if j + 1 == parts.footprints.len() { "" } else { "," }
            ));
        }
        s.push_str(&format!("      ]\n    }}{}\n", if i + 1 == rows.len() { "" } else { "," }));
    }
    s.push_str("  ]\n}\n");
    s
}

/// Every mesh a height-map collider or a prevent-building tag still owes, as `(home file, path id)`.
pub fn wanted_meshes(prefabs: &[(String, Parts)]) -> Vec<(String, i64)> {
    let mut out: BTreeSet<(String, i64)> = BTreeSet::new();
    for (_, parts) in prefabs {
        for h in parts.height_maps.iter().chain(&parts.water_maps) {
            if let Some(HeightCollider::Mesh { mesh: Some(r), vertices, .. }) = &h.collider {
                if vertices.is_empty() {
                    out.insert(r.clone());
                }
            }
        }
        for p in &parts.prevent {
            if let PreventCollider::Mesh { mesh: Some(r), aabb: None } = &p.collider {
                out.insert(r.clone());
            }
        }
    }
    out.into_iter().collect()
}

/// Fill in the geometry a caller resolved, keyed on the reference's home file AND path id.
pub fn fill_mesh(
    prefabs: &mut [(String, Parts)],
    key: &(String, i64),
    aabb: ([f32; 3], [f32; 3]),
    vertices: &[[f32; 3]],
    indices: &[u32],
) -> usize {
    let mut filled = 0;
    for (_, parts) in prefabs.iter_mut() {
        for h in parts.height_maps.iter_mut().chain(parts.water_maps.iter_mut()) {
            let Some(HeightCollider::Mesh { mesh: Some(r), aabb: slot, vertices: v, indices: i, .. }) =
                &mut h.collider
            else {
                continue;
            };
            if r != key {
                continue;
            }
            *slot = Some(aabb);
            *v = vertices.to_vec();
            *i = indices.to_vec();
            filled += 1;
        }
        for p in parts.prevent.iter_mut() {
            if let PreventCollider::Mesh { mesh: Some(r), aabb: slot } = &mut p.collider {
                if r == key {
                    *slot = Some(aabb);
                    filled += 1;
                }
            }
        }
    }
    filled
}

/// The collider as JSON: `{"kind":"box","center":..,"size":..}`, `sphere` (center, radius) or
/// `capsule` (center, radius, height, direction). Any other class is recorded by id, for the port
/// to refuse — `TryGetVolume` falls back to `Collider.bounds` there, a world AABB no bake can give.
fn first_collider(
    file: &mut File,
    sf: &SerializedFile,
    by_id: &BTreeMap<i64, usize>,
    node: &str,
    components: &[i64],
) -> PreventCollider {
    for cid in components {
        let Some(c) = by_id.get(cid).and_then(|i| sf.objects.get(*i)) else { continue };
        let kind = match c.class_id {
            CLASS_BOXCOLLIDER => "box",
            super::CLASS_SPHERECOLLIDER => "sphere",
            super::CLASS_CAPSULECOLLIDER => "capsule",
            CLASS_MESHCOLLIDER => "mesh",
            _ => continue,
        };
        let Ok(cv) = object::read(file, sf.nodes(c), c.start, c.size, sf.base) else { continue };
        if kind == "mesh" {
            let mesh = cv.get("m_Mesh").and_then(Value::as_asset_ref).map(|r| {
                let home = if r.file_id == 0 {
                    node.to_string()
                } else {
                    sf.externals.get(r.file_id as usize - 1).map(|e| base(e).to_string()).unwrap_or_default()
                };
                (home, r.path_id)
            });
            return PreventCollider::Mesh { mesh, aabb: None };
        }
        let number = |k: &str| cv.get(k).and_then(Value::as_f64).unwrap_or(0.0) as f32;
        let center = xyz(cv.get("m_Center"));
        return PreventCollider::Json(match kind {
            "box" => format!("{{\"kind\":\"box\",\"center\":{center:?},\"size\":{:?}}}", xyz(cv.get("m_Size"))),
            "sphere" => format!("{{\"kind\":\"sphere\",\"center\":{center:?},\"radius\":{:?}}}", number("m_Radius")),
            _ => format!(
                "{{\"kind\":\"capsule\",\"center\":{center:?},\"radius\":{:?},\"height\":{:?},\"direction\":{}}}",
                number("m_Radius"),
                number("m_Height"),
                cv.get("m_Direction").and_then(Value::as_i64).unwrap_or(1)
            ),
        });
    }
    PreventCollider::Json("null".into())
}

pub fn render_connects(prefabs: &[(String, Parts)]) -> String {
    let mut s = String::from("{\n  \"prefabs\": [\n");
    let rows: Vec<&(String, Parts)> = prefabs
        .iter()
        .filter(|(_, p)| {
            !p.connects.is_empty()
                || !p.grid_infos.is_empty()
                || !p.monuments.is_empty()
                || !p.prevent.is_empty()
                || !p.blockers.is_empty()
        })
        .collect();
    let index = |i: Option<usize>| i.map(|a| a.to_string()).unwrap_or_else(|| "null".into());
    for (i, (name, parts)) in rows.iter().enumerate() {
        let entrances = parts
            .grid_infos
            .iter()
            .map(|g| {
                let m = g.local.iter().map(|f| format!("{f:?}")).collect::<Vec<_>>().join(", ");
                format!("{{\"name\":{:?},\"local\":[{m}],\"chain\":{:?}}}", g.go_name, g.chain)
            })
            .collect::<Vec<_>>()
            .join(", ");
        let monuments = parts
            .monuments
            .iter()
            .map(|c| {
                let m = c.local.iter().map(|f| format!("{f:?}")).collect::<Vec<_>>().join(", ");
                format!(
                    "{{\"name\":{:?},\"type\":{},\"center\":{:?},\"size\":{:?},\"local\":[{m}]}}",
                    c.go_name, c.type_value, c.center, c.size
                )
            })
            .collect::<Vec<_>>()
            .join(", ");
        let prevent = parts
            .prevent
            .iter()
            .map(|p| {
                let m = p.local.iter().map(|f| format!("{f:?}")).collect::<Vec<_>>().join(", ");
                format!("{{\"name\":{:?},\"collider\":{},\"local\":[{m}]}}", p.go_name, p.collider.render())
            })
            .collect::<Vec<_>>()
            .join(", ");
        let blockers = parts
            .blockers
            .iter()
            .map(|b| {
                format!(
                    "{{\"name\":{:?},\"center\":{:?},\"size\":{:?},\"chain\":{:?}}}",
                    b.go_name, b.center, b.size, b.chain
                )
            })
            .collect::<Vec<_>>()
            .join(", ");
        s.push_str(&format!(
            "    {{\n      \"name\": {name:?},\n      \"entrances\": [{entrances}],\n      \
             \"monuments\": [{monuments}],\n      \"prevent\": [{prevent}],\n      \
             \"blockers\": [{blockers}],\n      \"connects\": [\n"
        ));
        for (j, c) in parts.connects.iter().enumerate() {
            let m = c.local.iter().map(|f| format!("{f:?}")).collect::<Vec<_>>().join(", ");
            s.push_str(&format!(
                "        {{\"name\":{:?},\"type\":{},\"anchor\":{},\"baseAnchor\":{},\"monument\":{},\"local\":[{m}],\"chain\":{:?}}}{}\n",
                c.go_name,
                c.type_value,
                index(c.anchor),
                index(c.base_anchor),
                index(c.monument),
                c.chain,
                if j + 1 == parts.connects.len() { "" } else { "," }
            ));
        }
        s.push_str(&format!("      ]\n    }}{}\n", if i + 1 == rows.len() { "" } else { "," }));
    }
    s.push_str("  ]\n}\n");
    s
}
