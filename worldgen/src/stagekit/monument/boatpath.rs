//! The `InfrastructureType.Boat` reachability gate — the last term in `PlaceMonuments`' accept chain.
//!
//! <!-- spec: Assembly-CSharp/PlaceMonuments -->
//! ```csharp
//! bool flag = false;
//! TerrainPathConnect[] componentsInChildren = prefab.Object.GetComponentsInChildren<TerrainPathConnect>(includeInactive: true);
//! foreach (TerrainPathConnect terrainPathConnect in componentsInChildren)
//! {
//!     if (terrainPathConnect.Type == InfrastructureType.Boat)
//!     {
//!         if (pathFinder == null)
//!         {
//!             int[,] array = TerrainPath.CreateBoatCostmap(4f);
//!             int length = array.GetLength(0);
//!             pathFinder = new PathFinder(array);
//!             pathTargets = new List<PathFinder.Point>
//!             {
//!                 new PathFinder.Point(0, 0),
//!                 new PathFinder.Point(0, length / 2),
//!                 new PathFinder.Point(0, length - 1),
//!                 new PathFinder.Point(length / 2, 0),
//!                 new PathFinder.Point(length / 2, length - 1),
//!                 new PathFinder.Point(length - 1, 0),
//!                 new PathFinder.Point(length - 1, length / 2),
//!                 new PathFinder.Point(length - 1, length - 1)
//!             };
//!         }
//!         PathFinder.Point point = PathFinder.GetPoint(pos + rot * Vector3.Scale(scale, terrainPathConnect.transform.localPosition), pathFinder.GetResolution(0));
//!         if (pathFinder.FindPathUndirected(new List<PathFinder.Point> { point }, pathTargets, 100000) == null)
//!         {
//!             flag = true;
//!             break;
//!         }
//!     }
//! }
//! ```
//!
//! # Why this is a struct and not a function
//!
//! `pathFinder` and `pathTargets` are `ref` parameters threaded from `Process` through
//! `TryFindSpawn` and `PlaceRemainingMonuments`, so **one costmap serves the whole stage instance**
//! and it is built from the terrain as it stood at the *first* candidate that reached this gate —
//! not per candidate, and not at the top of the stage. Rebuilding it per call would be both slower
//! and wrong on any instance that also writes the water map. [`BoatPath`] holds that lifetime.
//!
//! # `localPosition`, not the root offset
//!
//! The connect's offset is `terrainPathConnect.transform.localPosition`, which for a connect nested
//! below an intermediate child is relative to *that* child rather than to the prefab root. Every
//! Boat connect in the corpus is a direct child, so the two agree today. The port still reads
//! `$localPosition`, because that is what the C# reads, and the dump keeps the two apart so a
//! prefab that ever nests one is a visible change rather than a silent drift.
//!
//! # Reachability, not distance
//!
//! `FindPathUndirected` returns a node or `null`; nothing reads the path. So the gate is a pure
//! connectivity question over a binary costmap, and the heap's tie-breaking in
//! [`crate::stagekit::pathfinder`] cannot change its answer. What *can*
//! change it is the costmap's cell classification, which is why [`crate::terrain::waterlevel`] transcribes
//! `GetOverallWaterDepth` rather than approximating it.

use crate::unity::quat::Quat;
use crate::terrain::sample::{denormalize_x, denormalize_z, Sampler};
use crate::stagekit::pathfinder::{point, PathFinder, Point};
use crate::unity::{v3, Vec3};
use crate::terrain::waterlevel;

/// `TerrainPath.CreateBoatCostmap`'s depth argument at this call site.
const BOAT_DEPTH: f32 = 4.0;

/// `PathFinder.FindPathUndirected`'s depth cap at this call site.
const SEARCH_DEPTH: i32 = 100_000;

/// The stage-lifetime `ref pathFinder` / `ref pathTargets` pair.
///
/// Shared through `&self` rather than `&mut self` so that `placement::World` — which is `Copy` and
/// threaded through signatures already at `too_many_arguments` — can carry it without any of
/// them growing a mutable parameter. The interior mutability is confined to this file, and it buys
/// the game's *lazy* construction exactly: folders with no Boat connect never pay for a costmap.
pub struct BoatPath<'a> {
    /// `TerrainMeta.WaterMap`'s backing array. `None` means the running trace has no `water.bin` at
    /// this boundary, which makes the gate **untestable** rather than passing — see [`Self::accepts`].
    water: Option<&'a [i16]>,
    built: std::cell::RefCell<Option<Built>>,
    skipped: std::cell::Cell<usize>,
    rejected: std::cell::Cell<usize>,
    evaluated: std::cell::Cell<usize>,
}

struct Built {
    finder: PathFinder,
    targets: Vec<Point>,
}

impl<'a> BoatPath<'a> {
    pub fn new(water: Option<&'a [i16]>) -> Self {
        BoatPath {
            water,
            built: std::cell::RefCell::new(None),
            skipped: std::cell::Cell::new(0),
            rejected: std::cell::Cell::new(0),
            evaluated: std::cell::Cell::new(0),
        }
    }

    /// Candidates whose Boat connects were actually pathfound.
    ///
    /// **Report this, not just [`Self::rejected`].** A gate that rejects nothing and a gate that
    /// never runs produce the same score stream, and the second one is a port bug wearing the first
    /// one's clothes. Zero here on a folder that carries Boat connects means the candidates are
    /// dying earlier in the `||` chain and this gate is untested, whatever `rejected` says.
    pub fn evaluated(&self) -> usize {
        self.evaluated.get()
    }

    /// Candidates that reached the gate with no water map to evaluate it against. Read the same way
    /// as `Outcome::gates_skipped`: non-zero means this stage is untested here, not that it passed.
    pub(crate) fn skipped(&self) -> usize {
        self.skipped.get()
    }

    /// Candidates this gate actually rejected — the evidence that it is doing something.
    pub fn rejected(&self) -> usize {
        self.rejected.get()
    }

    /// `!flag` — every Boat connect must reach a map edge. A prefab with no Boat connect never
    /// touches the pathfinder, so the costmap is never built for such folders.
    pub(crate) fn accepts(
        &self,
        sampler: &Sampler,
        connects: &[Vec3],
        pos: Vec3,
        rot: Quat,
        scale: Vec3,
    ) -> bool {
        if connects.is_empty() {
            return true;
        }
        let Some(water) = self.water else {
            self.skipped.set(self.skipped.get() + 1);
            return true;
        };
        self.evaluated.set(self.evaluated.get() + 1);
        let mut built = self.built.borrow_mut();
        let built = built.get_or_insert_with(|| build(sampler, water));
        for local in connects {
            // `Vector3.Scale(scale, localPosition)` — the scale is the FIRST argument here, unlike
            // the modifier and placement call sites. Elementwise either way, but transcribed as
            // written; see [`crate::prefab::terrainmodifier::apply_all`] for the other order.
            let world = pos + rot.rotate(crate::unity::quat::scale(scale, *local));
            let at = crate::stagekit::pathfinder::grid_point(sampler, world, built.finder.resolution());
            if built.finder.find_path_undirected(&[at], &built.targets, SEARCH_DEPTH).is_none() {
                self.rejected.set(self.rejected.get() + 1);
                return false;
            }
        }
        true
    }
}

fn build(sampler: &Sampler, water: &[i16]) -> Built {
    let (costmap, res) = costmap(sampler, water, BOAT_DEPTH);
    Built { finder: PathFinder::new(costmap, res), targets: edge_targets(res) }
}

/// The eight `pathTargets`, in the game's declaration order. Order is not load-bearing here — the
/// search only reports whether *any* was reached — but it is cheap to keep and the list is the
/// clearest statement of what "the map edge" means: four corners and four edge midpoints.
fn edge_targets(res: i32) -> Vec<Point> {
    let (mid, last) = (res / 2, res - 1);
    vec![
        point(0, 0),
        point(0, mid),
        point(0, last),
        point(mid, 0),
        point(mid, last),
        point(last, 0),
        point(last, mid),
        point(last, last),
    ]
}

/// `TerrainPath.CreateBoatCostmap`.
///
/// <!-- spec: Assembly-CSharp/TerrainPath -->
/// ```csharp
/// int num = (int)((float)World.Size / 7.5f);
/// int[,] array = new int[num, num];
/// for (int i = 0; i < num; i++)
/// {
///     float normZ = ((float)i + 0.5f) / (float)num;
///     for (int j = 0; j < num; j++)
///     {
///         float normX = ((float)j + 0.5f) / (float)num;
///         if (WaterLevel.GetOverallWaterDepth(new Vector3(TerrainMeta.DenormalizeX(normX), 0f, TerrainMeta.DenormalizeZ(normZ)), waves: false, volumes: false) < depth)
///         {
///             array[j, i] = int.MaxValue;
///         }
///         else
///         {
///             array[j, i] = 1;
///         }
///     }
/// }
/// return array;
/// ```
///
/// `array[j, i]` is `[x, z]` and C# lays `int[num, num]` out row-major, so the flat index is
/// `x * res + z` — which is how [`PathFinder`] already addresses `costmap[p.x, p.y]`.
pub(crate) fn costmap(sampler: &Sampler, water: &[i16], depth: f32) -> (Vec<i32>, i32) {
    let res = (sampler.terrain.size as f32 / 7.5) as i32;
    let mut map = vec![0i32; (res * res) as usize];
    for i in 0..res {
        let norm_z = (i as f32 + 0.5) / res as f32;
        let z = denormalize_z(sampler.terrain, norm_z);
        for j in 0..res {
            let norm_x = (j as f32 + 0.5) / res as f32;
            let at = v3(denormalize_x(sampler.terrain, norm_x), 0.0, z);
            let navigable = waterlevel::overall_depth(sampler, water, at) >= depth;
            map[(j * res + i) as usize] = if navigable { 1 } else { i32::MAX };
        }
    }
    (map, res)
}

/// The Boat connects of one `monuments.json` prefab record, in the order the dump walked the
/// children — which is `GetComponentsInChildren`'s order, and so the order the reject loop breaks in.
///
/// Reads `$localPosition`, not `$rootPosition`: see the module docs. A record whose connect has
/// neither is an error rather than a skipped connect, because a dropped Boat connect is a silent
/// over-accept — exactly the failure this gate exists to close.
pub(crate) fn read_connects(path_connects: &[crate::formats::json::Value]) -> Result<Vec<Vec3>, String> {
    path_connects
        .iter()
        .filter(|c| c.get("Type").and_then(crate::formats::json::Value::string) == Some("Boat"))
        .map(|c| {
            c.get("$localPosition")
                .and_then(crate::formats::json::Value::vec3)
                .map(|p| v3(p[0], p[1], p[2]))
                .ok_or_else(|| {
                    "a Boat pathConnect has no $localPosition — the dump predates it, re-capture"
                        .to_string()
                })
        })
        .collect()
}

#[cfg(test)]
mod tests;
