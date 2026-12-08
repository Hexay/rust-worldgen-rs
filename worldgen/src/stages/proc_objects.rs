//! `ProcessProceduralObjects.Process`, **alpha layer only**.
//!
//! ## What the class actually is
//!
//! The stage itself is six lines:
//!
//! ```text
//! var list = SingletonComponent<WorldSetup>.Instance.ProceduralObjects;
//! if (!World.Cached)
//!     for (int i = 0; i < list.Count; i++) { var o = list[i]; if ((bool)o) o.Process(); }
//! list.Clear();
//! ```
//!
//! So the stage is a deferred sink and all the behaviour is in `ProceduralObject.Process`.
//! `ProceduralObject` is abstract with exactly **four** concrete subclasses in the assembly —
//! `AddToHeightMap`, `AddToWaterMap`, `AddToAlphaMap` and `MaterialSetup` — and only one of them
//! writes the alpha map:
//!
//! - `AddToHeightMap.Apply` — PhysX `Collider.Raycast` per cell against a `MeshCollider` whose mesh
//!   `PathList.CreateMesh` built. Height only; see [`height`] and PORT-STATUS §D.5.
//! - `AddToWaterMap.Process` — the same raycast plus `TopologyMap.AddTopology`. Water and topology.
//! - `MaterialSetup.Process` — calls `Setup()`, whose body is **empty** on the server build. Writes
//!   nothing.
//! - `AddToAlphaMap.Process` — no PhysX at all:
//!
//! <!-- spec: Assembly-CSharp/AddToAlphaMap#Process -->
//! ```csharp
//! OBB oBB = new OBB(base.transform, bounds);
//! Vector3 point = oBB.GetPoint(-1f, 0f, -1f);
//! Vector3 point2 = oBB.GetPoint(1f, 0f, -1f);
//! Vector3 point3 = oBB.GetPoint(-1f, 0f, 1f);
//! Vector3 point4 = oBB.GetPoint(1f, 0f, 1f);
//! TerrainMeta.AlphaMap.ForEachParallel(point, point2, point3, point4, delegate(int x, int z)
//! {
//!     TerrainMeta.AlphaMap.SetAlpha(x, z, 0f);
//! });
//! GameManager.Destroy(this);
//! ```
//!
//! Four OBB face points, an integer two-triangle rasterisation ([`raster`]), and a constant store —
//! `SetAlpha(x, z, 0f)` is `dst[z * res + x] = BitUtility.Float2Byte(0f)`, i.e. a literal `0` for
//! every cell. `TerrainMap<T>.InitArrays` aliases `src` and `dst` and nothing here calls `Push`, so
//! the write lands in the one array the snapshot dumps.
//!
//! The alpha slice claims `alpha` only; height is [`height`], water and topology are [`water`].
//!
//! ## The transform is in no standard capture
//!
//! `OBB(Transform, Bounds)` forwards to `OBB(transform.position, transform.lossyScale,
//! transform.rotation, bounds)`. `bounds` is in the per-object `stages.jsonl` record; the transform
//! is not — `AddToAlphaMap` sits on a child `GameObject` whose world transform is the prefab's
//! placement composed with a prefab-local offset from the asset bundle. [`read_dump`] reads it from
//! `procobj-alpha.bin` when present, else the objects are composed from the library (see `alpha`).

use std::path::Path;

use crate::unity::gjk::{Bounds, Obb};
use crate::unity::quat::quat;
use crate::terrain::sample;
use crate::unity::{v3, Vec3};

use crate::stagekit::{StageCtx, StageOut};

mod alpha;
mod halves;
pub(crate) mod height;
pub(crate) mod raster;
mod registration;
pub(crate) mod replay;
pub(crate) mod spawned;
pub(crate) mod trigrid;
pub(crate) mod water;

use alpha::run_alpha;
use halves::{load_prefabs, run_both, run_rivers};
use raster::Cell;

/// One `AddToAlphaMap` as the game held it when `Process` ran, plus the game's own answers for the
/// two intermediate steps.
pub(crate) struct Object {
    /// The enclosing `ProcessProceduralObjects` record's order. **Not** the object's own order:
    /// `stages.jsonl` nests each `AddToAlphaMap`'s own counter inside the stage record, so filtering
    /// on the object's number would match nothing.
    pub(crate) stage_order: u32,
    /// The object's own `stages.jsonl` order, for cross-referencing its `bounds` record.
    #[cfg_attr(not(test), allow(dead_code))] // read only by tests
    pub(crate) order: u32,
    pub(crate) name: String,
    pub(crate) position: Vec3,
    pub(crate) rotation: crate::unity::quat::Quat,
    pub(crate) lossy_scale: Vec3,
    pub(crate) bounds: Bounds,
    /// `GetPoint(-1,0,-1)`, `(1,0,-1)`, `(-1,0,1)`, `(1,0,1)` as the game computed them.
    pub(crate) points: [Vec3; 4],
    /// The four `Vector2i` the `ForEachParallel(Vector3 …)` overload derived from those points.
    pub(crate) cells: [Cell; 4],
    /// How many times the delegate fired.
    pub(crate) writes: u32,
    /// Composed from the prefab library rather than read from a capture, so `points`, `cells` and
    /// `writes` are placeholders and the cross-checks against them must not run. Not an `Option` on
    /// each field: the three are either all the game's or all absent, and three `Option`s would let
    /// a caller check one and forget the others.
    pub(crate) derived: bool,
}

/// `procobj-alpha.bin`, little-endian raw IEEE bits throughout: JSON float formatting cannot carry
/// every bit pattern (see PORT-STATUS §D.2).
///
/// One record, repeated to end of file:
///
/// ```text
/// i32      stageOrder         // the enclosing ProcessProceduralObjects record's order
/// i32      order              // the stages.jsonl order of this AddToAlphaMap record
/// i32      nameLength, utf8 name         // gameObject.name, for diagnostics
/// f32 x 3  transform.position
/// f32 x 4  transform.rotation (x, y, z, w)
/// f32 x 3  transform.lossyScale
/// f32 x 3  bounds.center
/// f32 x 3  bounds.size                    // Bounds ctor size, NOT extents
/// f32 x 12 GetPoint(-1,0,-1) (1,0,-1) (-1,0,1) (1,0,1)
/// i32 x 8  the four Vector2i, x then y
/// i32      the number of SetAlpha calls
/// ```
///
/// The last three groups are redundant with the first three and are the point of the file: they
/// split "the OBB is wrong", "the `Index` calls are wrong" and "the rasteriser is wrong" into three
/// separately falsifiable claims, the same way the height dump splits mesh from raycast from write.
/// A layer diff alone scores only their composition.
pub(crate) fn read_dump(path: &Path) -> Result<Vec<Object>, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut at = 0usize;
    let mut out = Vec::new();

    let need = |at: usize, n: usize, len: usize| -> Result<(), String> {
        if at + n > len {
            return Err(format!("truncated record at byte {at}"));
        }
        Ok(())
    };

    while at < bytes.len() {
        need(at, 12, bytes.len())?;
        let stage_order = i32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
        let order = i32::from_le_bytes(bytes[at + 4..at + 8].try_into().unwrap());
        let name_len = i32::from_le_bytes(bytes[at + 8..at + 12].try_into().unwrap());
        at += 12;
        if !(0..=4096).contains(&name_len) {
            return Err(format!("implausible name length {name_len} at byte {at}"));
        }
        let name_len = name_len as usize;
        need(at, name_len, bytes.len())?;
        let name = String::from_utf8_lossy(&bytes[at..at + name_len]).into_owned();
        at += name_len;

        // 3 + 4 + 3 + 3 + 3 + 12 floats, then 8 + 1 ints.
        need(at, 4 * (28 + 9), bytes.len())?;
        let mut f = || {
            let value = f32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
            at += 4;
            value
        };
        let position = v3(f(), f(), f());
        let rotation = quat(f(), f(), f(), f());
        let lossy_scale = v3(f(), f(), f());
        let center = v3(f(), f(), f());
        let size = v3(f(), f(), f());
        let points = [v3(f(), f(), f()), v3(f(), f(), f()), v3(f(), f(), f()), v3(f(), f(), f())];
        let mut i = || {
            let value = i32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
            at += 4;
            value
        };
        let cells = [
            Cell { x: i(), y: i() },
            Cell { x: i(), y: i() },
            Cell { x: i(), y: i() },
            Cell { x: i(), y: i() },
        ];
        let writes = i();

        out.push(Object {
            stage_order: stage_order as u32,
            order: order as u32,
            name,
            position,
            rotation,
            lossy_scale,
            bounds: Bounds::from_size(center, size),
            points,
            cells,
            writes: writes as u32,
            derived: false,
        });
    }
    Ok(out)
}

/// `new OBB(base.transform, bounds)` then the four `GetPoint` calls, in the C#'s order.
pub(crate) fn face_points(object: &Object) -> [Vec3; 4] {
    let obb = Obb::new(object.position, object.lossy_scale, object.rotation, object.bounds);
    [
        obb.get_point(-1.0, 0.0, -1.0),
        obb.get_point(1.0, 0.0, -1.0),
        obb.get_point(-1.0, 0.0, 1.0),
        obb.get_point(1.0, 0.0, 1.0),
    ]
}

/// The `ForEachParallel(Vector3, Vector3, Vector3, Vector3, Action<int, int>)` overload's own first
/// four lines: `Index(NormalizeX(v.x))`, `Index(NormalizeZ(v.z))`. `y` is never read.
pub(crate) fn cells(terrain: &crate::terrain::Terrain, points: &[Vec3; 4], res: i32) -> [Cell; 4] {
    let cell = |p: &Vec3| Cell {
        x: sample::index(sample::normalize_x(terrain, p.x), res),
        y: sample::index(sample::normalize_z(terrain, p.z), res),
    };
    [cell(&points[0]), cell(&points[1]), cell(&points[2]), cell(&points[3])]
}

pub(crate) fn run(ctx: &StageCtx) -> Result<StageOut, String> {
    // The halves are keyed on their own inputs so a missing alpha input never blocks height/water.
    // Height and water interleave: `AddToWaterMap` reads the ground — see `registration`.
    let (height, water) = match load_prefabs(ctx) {
        Ok((library, rules)) => run_both(ctx, &library, rules.as_deref()),
        Err(e) => {
            // The stage still claims alpha, so without this line the missing height reads as STALE upstream.
            crate::say!("  AddToHeightMap: not run, height left as the boundary's — {e}");
            (Err(e), run_rivers(ctx))
        }
    };
    let alpha = run_alpha(ctx);

    match (height, alpha) {
        (Err(h), Err(a)) => Err(format!("{h}\n         and {a}")),
        (height, alpha) => Ok(StageOut {
            height: height.ok(),
            alpha: alpha.ok(),
            water: water.as_ref().map(|(w, _)| w.clone()),
            topology: water.map(|(_, t)| t),
            ..StageOut::default()
        }),
    }
}

#[cfg(test)]
mod tests;
