//! What `GenerateRailBranching` and `GenerateRailSiding` both need: the rail costmap, the A* that
//! walks it, and the path post-processing every rail segment ends with.
//!
//! Both stages mutate an existing rail network rather than building one, so both start by reading
//! the rails the ring and layout stages left in the `-in` snapshot, and both finish by resampling
//! their new segments and stamping them into the placement map. Keeping that here rather than in
//! either stage is what stops two subtly different `AdjustPlacementMap`s entering the codebase.

use std::collections::HashSet;
use std::path::Path;

use crate::stagekit::path::{PathInterpolator, PathList};
use crate::stagekit::pathfinder::{grid_point, Point};
use crate::stagekit::StageCtx;
use crate::unity::quat::Quat;
use crate::terrain::sample::Sampler;
use crate::unity::{self, v3, Vec3};

pub(crate) fn rot_left() -> Quat {
    Quat::euler(0.0, -90.0, 0.0)
}

/// `Mathf.SmoothStep`, which is not `math.smoothstep` in `mathx`: it clamps `t` to [0,1] and then
/// blends the *endpoints*, so `SmoothStep(0, 2, t)` returns twice the cubic rather than the cubic
/// of a rescaled input. The C# cubic is `(3F * t) * t`; don't reassociate it.
pub(crate) use crate::unity::smooth_step;

/// `Mathf.Sign` — zero is positive.
pub(crate) fn sign(value: f32) -> f32 {
    if value >= 0.0 {
        1.0
    } else {
        -1.0
    }
}

/// `Vector3.SignedAngle`. `Vector3.Angle` is the unsigned magnitude; the sign comes from the
/// cross product projected onto `axis`, and `Mathf.Sign` of that never returns zero.
pub(crate) fn signed_angle(from: Vec3, to: Vec3, axis: Vec3) -> f32 {
    let angle = from.angle(to);
    let cross = v3(
        from.y * to.z - from.z * to.y,
        from.z * to.x - from.x * to.z,
        from.x * to.y - from.y * to.x,
    );
    let sign = sign(axis.x * cross.x + axis.y * cross.y + axis.z * cross.z);
    (angle as f64 * sign as f64) as f32
}

/// `Vector3.Normalize` — the static form, which returns zero below `kEpsilon` rather than NaN.
pub(crate) fn normalize(v: Vec3) -> Vec3 {
    v.normalized()
}

/// A `Vector3` keyed the way `HashSet<Vector3>` keys it: `Vector3.Equals(Vector3)` is exact
/// component equality, *not* the approximate `operator ==`. Two nodes a nanometre apart are
/// distinct keys, which is why the junction set can be transcribed as a bit-pattern set.
pub(crate) type NodeKey = (u32, u32, u32);

pub(crate) fn node_key(v: Vec3) -> NodeKey {
    (v.x.to_bits(), v.y.to_bits(), v.z.to_bits())
}

/// Every rail node that comes within `spacing` of a node on a *different* rail — the junctions
/// both stages refuse to branch or side out of.
pub(crate) fn junction_nodes(rails: &[PathList], spacing_sqr: f32) -> HashSet<NodeKey> {
    let mut junctions = HashSet::new();
    for (index, rail) in rails.iter().enumerate() {
        for (other_index, other) in rails.iter().enumerate() {
            if index == other_index {
                continue;
            }
            for node in &rail.path.points {
                for existing in &other.path.points {
                    if (*node - *existing).sqr_magnitude() < spacing_sqr {
                        junctions.insert(node_key(*node));
                        break;
                    }
                }
            }
        }
    }
    junctions
}

/// The rails the stage found in `TerrainMeta.Path.Rails`. Both stages append to this list and are
/// scored against the whole of it, so the input rails have to come through untouched — points and
/// tangents are taken from the dump rather than recomputed.
///
/// No rails at all reads as none rather than as an error — size 1000 generates none, and the probe
/// writes no dump for a world with nothing to dump.
pub(crate) fn read_rails(ctx: &StageCtx) -> Result<Vec<PathList>, String> {
    crate::stagekit::path::read_remeasured(ctx, "Rail")
}

/// `CreateSegment` in all three rail stages. They differ only in `Hierarchy` — 1 in
/// `GenerateRailLayout` and `GenerateRailBranching`, 2 in `GenerateRailSiding` — which is why it is
/// a parameter and not a constant here.
pub(crate) fn rail_list(name: String, path: PathInterpolator, hierarchy: i32) -> PathList {
    PathList {
        name,
        path,
        spline: true,
        start: false,
        end: false,
        width: 4.0,
        inner_padding: 1.0,
        outer_padding: 1.0,
        inner_fade: 1.0,
        outer_fade: 32.0,
        random_scale: 1.0,
        mesh_offset: 0.0,
        terrain_offset: -0.125,
        splat: 128,
        topology: 524288,
        hierarchy,
    }
}

/// `TerrainMeta.Path.Monuments`, each monument's `TerrainPathConnect` children of type Rail, in
/// world space — Rail Branching's `PushPointsAdditional`.
///
/// **This is a capture gap, not a computation.** The boundary snapshot's `landmarks.json` records
/// the placed monuments but not their path connectors, and `MonumentDump.cs` only walks
/// `assets/bundled/prefabs/autospawn/`, so the train-tunnel entrance prefabs under
/// `assets/content/structures/train_tunnels/` have no dump entry at all. The prefab dump from a
/// monument capture of the same world supplies the rest; `MAPX_MONUMENTS` points at it, defaulting
/// to `monuments.json` in the trace root. With no dump the list comes back empty, which is what the
/// game does on a map whose monuments carry no rail connectors — and is wrong on one that does.
pub(crate) fn rail_connect_points(
    ctx: &StageCtx,
    sampler: &Sampler,
    res: i32,
) -> Result<Vec<Point>, String> {
    use crate::formats::json::{self, Value};

    let input_dir = ctx.input_dir;
    // No boundary under `generate`, and no capture gap either: the port's own Path.Monuments holds
    // every monument with its connectors composed, child MonumentInfos included.
    if !input_dir.join("landmarks.json").is_file() {
        return Ok(crate::stagekit::monument::connects::read(ctx)?
            .iter()
            .flat_map(|monument| monument.connects.iter())
            .filter(|connect| connect.kind == "Rail")
            .map(|connect| grid_point(sampler, connect.position, res))
            .collect());
    }

    let dump = match ctx.inputs.rules.monuments.clone() {
        Some(path) => path,
        None => match input_dir.parent().and_then(Path::parent) {
            Some(root) => root.join("monuments.json"),
            None => return Ok(Vec::new()),
        },
    };
    // Refuse rather than return none. An absent dump and a world whose monuments carry no rail
    // connectors are indistinguishable here; missing connectors silently keep branches the game
    // rejects.
    if !dump.exists() {
        return Err(format!(
            "no monument dump at {} — set MAPX_MONUMENTS, or use a capture whose -AllStages profile \
             wrote its own monuments.json. Without it the rail connectors are invisible and this \
             stage returns a wrong answer rather than none.",
            dump.display()
        ));
    }
    let prefabs = crate::prefab::monument::read(&dump)?;

    let text = std::fs::read_to_string(input_dir.join("landmarks.json"))
        .map_err(|e| format!("{}: {e}", input_dir.join("landmarks.json").display()))?;
    let landmarks = json::parse(&text).map_err(|e| format!("{}: {e}", dump.display()))?;

    let mut points = Vec::new();
    for placed in landmarks.get("monuments").map(Value::array).unwrap_or_default() {
        let name = placed.get("name").and_then(Value::string).unwrap_or_default();
        let Some(prefab) = prefabs.iter().find(|p| p.name == name) else { continue };
        let (Some(position), Some(rotation), Some(scale)) = (
            placed.get("position").and_then(Value::vec3),
            placed.get("rotation"),
            placed.get("scale").and_then(Value::vec3),
        ) else {
            continue;
        };
        // The probe writes a quaternion as `[x, y, z, w]` or as named fields, as it does elsewhere.
        let component = |at: usize, key: &str| {
            rotation
                .array()
                .get(at)
                .and_then(Value::f32)
                .or_else(|| rotation.get(key).and_then(Value::f32))
                .unwrap_or(0.0)
        };
        let position = v3(position[0], position[1], position[2]);
        let rotation = crate::unity::quat::quat(
            component(0, "x"),
            component(1, "y"),
            component(2, "z"),
            component(3, "w"),
        );
        let scale = v3(scale[0], scale[1], scale[2]);

        for connect in prefab.rules.get("pathConnects").into_iter().flatten() {
            if connect.get("Type").and_then(Value::string) != Some("Rail") {
                continue;
            }
            let Some(local) = connect.get("$localPosition") else { continue };
            let component = |key: &str| local.get(key).and_then(Value::f32).unwrap_or(0.0);
            // `transform.position` for a child of the monument root. The connectors this matters
            // for are root children; a nested one would need its parent chain, which is not dumped.
            let local = crate::unity::quat::scale(
                v3(component("x"), component("y"), component("z")),
                scale,
            );
            points.push(grid_point(sampler, position + rotation.rotate(local), res));
        }
    }
    Ok(points)
}

// ---------------------------------------------------------------------------------------------
// Path post-processing
// ---------------------------------------------------------------------------------------------

/// `PathInterpolator.Smoothen(iterations, multipliers, filter)`. The unfiltered form lives in
/// `stagekit/path.rs`; this one exists because Rail Branching tapers its smoothing at both ends, and the
/// filter multiplies the whole multiplier vector rather than the blend weight.
pub(crate) fn smoothen_filtered(
    path: &mut PathInterpolator,
    iterations: usize,
    multipliers: Vec3,
    filter: &dyn Fn(i32) -> f32,
) {
    let last = path.points.len() - 1;
    for _ in 0..iterations {
        let mut index = if path.circular { 0 } else { 1 };
        while index < last {
            smoothen_index(path, index, multipliers, filter);
            index += 2;
        }
        let mut index = if path.circular { 1 } else { 2 };
        while index < last {
            smoothen_index(path, index, multipliers, filter);
            index += 2;
        }
    }
}

fn smoothen_index(
    path: &mut PathInterpolator,
    i: usize,
    multipliers: Vec3,
    filter: &dyn Fn(i32) -> f32,
) {
    let previous = if i == 0 { path.points.len() - 2 } else { i - 1 };
    let (before, current, after) = (path.points[previous], path.points[i], path.points[i + 1]);

    let mut smoothed = (before + current + current + after) * 0.25;
    // `multipliers *= filter(i)` — a Vector3 scale, so each component rounds at its own store, and
    // the `!= Vector3.one` guard can never pass here: one component of each multiplier is zero.
    let m = multipliers * (*filter)(i as i32);
    smoothed.x = unity::lerp_unclamped(current.x, smoothed.x, m.x);
    smoothed.y = unity::lerp_unclamped(current.y, smoothed.y, m.y);
    smoothed.z = unity::lerp_unclamped(current.z, smoothed.z, m.z);

    path.points[i] = smoothed;
    if i == 0 {
        let last = path.points.len() - 1;
        path.points[last] = path.points[0];
    }
}
