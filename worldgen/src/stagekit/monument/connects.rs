//! `TerrainMeta.Path.Monuments` from a boundary snapshot, with each monument's `TerrainPathConnect`
//! children in world space.
//!
//! Shared by every stage that pathfinds between monuments — `GenerateRoadLayout` and
//! `GenerateRailLayout`. A capture that records the placed connectors answers directly; an older one
//! only has the prefab library's root-relative positions, and then the join is the awkward part: the
//! snapshot has the placements and the prefab dump has the connectors, and composing the two is not
//! bit-exact for a nested connector. See [`world_connects`] and [`place`].

use crate::formats::json::{self, Value};
use crate::unity::quat;
use crate::stagekit::StageCtx;
use crate::unity::{v3, Vec3};

mod library;
mod spawns;

use library::prefab_connects;
use spawns::from_spawns;

#[cfg(test)]
mod tests;

/// One `TerrainPathConnect` child, in world space once [`read`] has placed it.
#[derive(Clone)]
pub(crate) struct Connect {
    /// `InfrastructureType` — "Road", "Rail", "Trail", "Powerline".
    pub(crate) kind: String,
    /// `transform.position`.
    pub(crate) position: Vec3,
    /// `transform.forward`.
    pub(crate) forward: Vec3,
    /// The rotation relative to the monument root, while this is still prefab-relative. See
    /// [`place`]; `None` once the forward is already a world one.
    local_rotation: Option<quat::Quat>,
}

pub(crate) struct Monument {
    pub(crate) kind: String,
    pub(crate) position: Vec3,
    /// `MonumentInfo.Bounds.extents`.
    pub(crate) extents: Vec3,
    pub(crate) connects: Vec<Connect>,
}

/// `TerrainMeta.Path.Monuments` as the snapshot recorded it, joined to the prefab library's
/// `TerrainPathConnect` children.
pub(crate) fn read(ctx: &StageCtx) -> Result<Vec<Monument>, String> {
    let path = ctx.input_dir.join("landmarks.json");
    if !path.is_file() {
        return from_spawns(ctx);
    }
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let root = json::parse(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut library = None;
    // Gathered before the walk rather than during it: the library load has to know every name it
    // will ever be asked for, or it cannot stop early. See [`prefab_connects`].
    let mut wanted: Vec<String> = root
        .get("monuments")
        .map(Value::array)
        .unwrap_or_default()
        .iter()
        .filter(|entry| entry.get("pathConnects").is_none())
        .filter_map(|entry| entry.get("name").and_then(Value::string).map(str::to_string))
        .collect();
    wanted.sort();
    wanted.dedup();

    let mut monuments = Vec::new();
    for entry in root.get("monuments").map(Value::array).unwrap_or_default() {
        let name = entry.get("name").and_then(Value::string).unwrap_or_default().to_string();
        let vector = |key: &str| entry.get(key).and_then(Value::vec3).map(|c| v3(c[0], c[1], c[2]));
        let rotation = entry.get("rotation").map(Value::array).unwrap_or_default();
        let component = |at: usize| rotation.get(at).and_then(Value::f32).unwrap_or_default();
        let position = vector("position").ok_or("monument entry has no position")?;
        let rotation = quat::quat(component(0), component(1), component(2), component(3));

        let connects = match entry.get("pathConnects") {
            Some(dumped) => world_connects(dumped),
            None => {
                crate::runtime::degraded::note(
                    "$worldPosition",
                    "landmarks.json pathConnects",
                    "connector world positions are recomposed from the prefab triple instead of \
                     read back, which cannot reproduce Unity's ancestor walk for a nested \
                     connector — expect a residual of a few times 1e-5 on point 0 of a spur",
                    "captures written after Snapshots.cs began dumping the placed connectors carry \
                     it; grep the corpus for $worldPosition",
                );
                if library.is_none() {
                    library = Some(prefab_connects(ctx.trace, &wanted)?);
                }
                let prefab = library.as_ref().unwrap().get(&name).cloned().unwrap_or_default();
                // The recorded `scale` here is lossyScale; the stored one is 1 — see `place`.
                place(prefab, position, rotation, v3(1.0, 1.0, 1.0))
            }
        };

        monuments.push(Monument {
            kind: entry.get("type").and_then(Value::string).unwrap_or_default().to_string(),
            position,
            extents: entry
                .path("bounds.size")
                .and_then(Value::vec3)
                .map(|c| v3(c[0] * 0.5, c[1] * 0.5, c[2] * 0.5))
                .unwrap_or_default(),
            connects,
        });
    }
    Ok(monuments)
}

/// The rotation a placed prefab's `Transform` HOLDS, which is what its children compose with.
///
/// Not the spawn argument. Assigning a rotation to a `Transform` runs it through `NormalizeSafe`, so
/// the stored quaternion is `Euler(eulerAngles)` normalised — up to an ulp off the argument per
/// component, which carries into child connectors. The argument itself is still what
/// `ApplyTerrainPlacements` receives; see `placementmatrix` and `tests`.
pub(crate) fn stored_rotation(spawn: &crate::formats::addprefab::Added) -> quat::Quat {
    quat::Quat::euler(spawn.euler.x, spawn.euler.y, spawn.euler.z).normalize_safe()
}

/// `TerrainPathConnect.transform.position` and `.forward`, recorded off the placed instance.
///
/// Preferred over composing the prefab's root-relative triple onto the monument transform, which is
/// what [`place`] does: `Transform.position` is native and walks the ancestor chain with *local*
/// transforms, so for a connector nested under a parent — the train tunnel entrances hang off the
/// network `GenerateDungeonGrid` builds — the two disagree in the last two to four bits.
fn world_connects(dumped: &Value) -> Vec<Connect> {
    let entries = dumped.array();
    let connects: Vec<Connect> = entries
        .iter()
        .filter_map(|connect| {
            let at = |key: &str| connect.get(key).and_then(Value::vec3).map(|c| v3(c[0], c[1], c[2]));
            Some(Connect {
                kind: connect.get("Type").and_then(Value::string)?.to_string(),
                position: at("$worldPosition")?,
                forward: at("$worldForward")?,
                local_rotation: None,
            })
        })
        .collect();

    // A dropped connect is a *missing spur*, not a less precise one, so it would present as a whole
    // path absent rather than as a residual — the one failure this file must never do quietly.
    if connects.len() != entries.len() {
        crate::runtime::degraded::note(
            "$worldPosition/$worldForward",
            "landmarks.json pathConnects, on an entry that has the array",
            &format!(
                "{} of {} connectors were dropped for want of a complete triple, so the spurs \
                 they anchor are missing entirely rather than merely imprecise",
                entries.len() - connects.len(),
                entries.len()
            ),
            "a partially-written pathConnects array — re-capture rather than fall back, since the \
             prefab-library path is not reachable once the array exists",
        );
    }
    connects
}

/// Prefab-relative connectors placed by the monument's stored transform — every trace-free run, and
/// captures older than `$worldPosition`.
///
/// Position is `Quat::transform_point_native`, the engine's own composition, NOT `rotate_native`.
/// `scale` must be the STORED scale the engine multiplies by — a spawn's is exactly 1 — and never a
/// landmarks `scale`, which is `lossyScale` and scores worse than leaving it out.
///
/// The forward is the world rotation applied to +z, and the world rotation is the native product
/// `rotation × local` — rotating the flattened root-relative forward instead is ulps out, and the
/// spur walk steps along it.
///
/// A NESTED connector is still wrong by metres: its `$localPosition` is relative to an intermediate
/// parent whose pose no dump records, so this places it as though it hung off the root.
fn place(mut connects: Vec<Connect>, position: Vec3, rotation: quat::Quat, scale: Vec3) -> Vec<Connect> {
    for connect in &mut connects {
        connect.position = rotation.transform_point_native(position, scale, connect.position);
        connect.forward = match connect.local_rotation.take() {
            Some(local) => rotation.mul_native(local).rotate_native(v3(0.0, 0.0, 1.0)),
            None => rotation.rotate_native(connect.forward),
        };
    }
    connects
}

/// `MonumentInfo.GetPathFinderRadius` — the monument's bounds in costmap cells, as the radius the
/// layout stages push their routes out of.
pub(crate) fn path_finder_radius(monument: &Monument, terrain: &crate::terrain::Terrain, res: i32) -> i32 {
    let one_over = terrain.one_over_size_x();
    let a = monument.extents.x * one_over;
    let b = monument.extents.z * one_over;
    // The product narrows at CeilToInt's float parameter: 6.0000000004 is 6 there, 7 in double.
    ((crate::unity::max(a, b) as f64 * res as f64) as f32 as f64).ceil() as i32
}
