//! `world.json`'s `spawnTimings`: which prefab the run spawned, where, and how turned.
//!
//! ## Which dump, and why not `prefabs.json`
//!
//! `World.AddPrefab` writes the prefab to the serialiser and *then* re-derives its rotation:
//!
//! ```csharp
//! Serialization.AddPrefab(category, prefab.ID, position, rotation, scale);  // -> prefabs.json
//! rotation = Quaternion.Euler(rotation.eulerAngles);
//! SpawnPrefab(category, prefab, position, rotation, scale);                 // -> spawnTimings
//! ```
//!
//! So the two dumps bracket the round trip: `prefabs.json` holds `eulerAngles` of the original,
//! `world.json`'s `spawnTimings` holds the quaternion that came back. They are index-aligned —
//! same order, ids equal at every index — because both are appended once per spawn.
//!
//! This reads `spawnTimings`, for two reasons. It carries the prefab's **asset path**, which is how
//! a record is attributed to a stage at all; and its rotation is the post-round-trip quaternion, so
//! a stage claims the transform it actually stamped with rather than one converted for comparison.
//! `prefabs.json` needs an id-to-name map it does not carry and would compare through
//! [`crate::unity::quat::Quat::euler_angles_yaw`], which is the port's own code and so cannot check itself.

use std::path::Path;

use crate::formats::json::{self, Value};
use crate::unity::quat::{quat, Quat};
use crate::unity::{v3, Vec3};

/// One `World.AddPrefab`, as the game spawned it.
#[derive(Clone, Debug)]
pub struct Spawned {
    pub(crate) id: u32,
    /// The asset path, lowercased — the key attribution runs on.
    pub(crate) name: String,
    pub(crate) position: Vec3,
    /// **Post** round trip: `Quaternion.Euler(rotation.eulerAngles)`, which is what `SpawnPrefab`
    /// and therefore every `TerrainPlacement` frame was built from.
    pub(crate) rotation: Quat,
    pub(crate) scale: Vec3,
}

/// Every spawn in the run, in order.
pub(crate) fn read(trace: &Path) -> Result<Vec<Spawned>, String> {
    let path = trace.join("world.json");
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let root = json::parse(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    let timings = root.get("spawnTimings").map(Value::array).unwrap_or(&[]);
    if timings.is_empty() {
        return Err(format!(
            "{} has no spawnTimings — a capture written before World.spawnTimings was dumped \
             cannot answer for prefab placement",
            path.display()
        ));
    }

    timings
        .iter()
        .map(|entry| {
            let vector = |key: &str| {
                entry.get(key).and_then(Value::vec3).map(|c| v3(c[0], c[1], c[2])).unwrap_or_default()
            };
            let rotation = entry.get("rotation").map(Value::array).unwrap_or(&[]);
            let at = |i: usize| rotation.get(i).and_then(Value::f32).unwrap_or_default();
            Ok(Spawned {
                id: entry.path("prefab.ID").and_then(Value::i64).unwrap_or(0) as u32,
                name: entry
                    .path("prefab.Name")
                    .and_then(Value::string)
                    .unwrap_or_default()
                    .to_lowercase(),
                position: vector("position"),
                rotation: quat(at(0), at(1), at(2), at(3)),
                scale: vector("scale"),
            })
        })
        .collect()
}
