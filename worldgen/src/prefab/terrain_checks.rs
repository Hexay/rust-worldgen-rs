//! `ApplyTerrainFilters` and `ApplyTerrainChecks` — the two rule gates a monument prefab can
//! actually carry. Bodies are transcribed in docs/spec/PLACEMENT-SPEC.md §4a and §4b.
//!
//! Both share a shape worth stating once: the attribute's `worldPosition` is a prefab-local offset
//! baked in world units, so it is **scaled, then rotated, then added** to the candidate position —
//! never translated by the prefab root. The only difference between the two is that a filter always
//! rotates and a check consults its own `Rotate` flag.
//!
//! `WaterCheck` has no body here on purpose: the asset survey found zero prefabs carrying one in the
//! entire game, so `ApplyWaterChecks` is unreachable and any body written for it would be code no
//! oracle can reach. See docs/spec/PLACEMENT-SPEC.md §5. `EnvironmentVolumeCheck` is still counted as skipped.

use crate::formats::json::Value;
use crate::unity::quat;
use crate::terrain::sample::Sampler;
use crate::prefab::spawnfilter::SpawnFilter;
use crate::terrain::Terrain;
use crate::unity::quat::Quat;
use crate::unity::Vec3;

#[derive(Clone, Copy, Debug)]
pub struct TerrainFilter {
    pub(crate) world_position: Vec3,
    pub(crate) filter: SpawnFilter,
    pub(crate) check_placement_map: bool,
    pub(crate) check_terrain_bounds: bool,
    pub(crate) check_topology_radius: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct TerrainCheck {
    pub(crate) world_position: Vec3,
    pub(crate) rotate: bool,
    pub(crate) extents: f32,
}

/// Reads a `terrainFilters` array of `monuments.json`. Defaults are the C# field initialisers —
/// note `CheckPlacementMap` initialises to `true`, so an absent key is a checked map, not a skipped one.
pub(crate) fn read_filters(entries: &[Value]) -> Result<Vec<TerrainFilter>, String> {
    entries
        .iter()
        .map(|entry| {
            Ok(TerrainFilter {
                world_position: world_position(entry),
                filter: crate::prefab::spawnfilter::read(entry.get("Filter"))?,
                check_placement_map: !matches!(entry.get("CheckPlacementMap"), Some(Value::Bool(false))),
                check_terrain_bounds: matches!(entry.get("CheckTerrainBounds"), Some(Value::Bool(true))),
                check_topology_radius: entry.get("CheckTopologyRadius").and_then(Value::f32).unwrap_or(0.0),
            })
        })
        .collect()
}

/// Reads a `terrainChecks` array of `monuments.json`. Defaults are the C# field initialisers.
pub(crate) fn read_checks(entries: &[Value]) -> Vec<TerrainCheck> {
    entries
        .iter()
        .map(|entry| TerrainCheck {
            world_position: world_position(entry),
            rotate: !matches!(entry.get("Rotate"), Some(Value::Bool(false))),
            extents: entry.get("Extents").and_then(Value::f32).unwrap_or(1.0),
        })
        .collect()
}

/// The attribute's baked world-units offset. Absent means the origin, which is a no-op offset.
fn world_position(entry: &Value) -> Vec3 {
    entry
        .get("worldPosition")
        .and_then(Value::vec3)
        .map_or(Vec3::default(), |c| crate::unity::v3(c[0], c[1], c[2]))
}

/// `TerrainMeta.OutOfBounds`, decompiled from `Assembly-CSharp.dll`. Four early returns in x, z,
/// x, z order — the y axis is not tested at all.
///
/// Wide: `Position.x + Size.x` is compared directly, and a comparison is not one of Mono's four
/// narrowing points, so the sum is evaluated in f64. It happens to be exact at every size the
/// corpus covers (`-2250 + 4500`), which is why this is spelled rather than measured.
pub(crate) fn out_of_bounds(terrain: &Terrain, pos: Vec3) -> bool {
    pos.x < terrain.position.x
        || pos.z < terrain.position.z
        || f64::from(pos.x) > f64::from(terrain.position.x) + f64::from(terrain.extent.x)
        || f64::from(pos.z) > f64::from(terrain.position.z) + f64::from(terrain.extent.z)
}

impl TerrainFilter {
    /// `TerrainFilter.Check`.
    fn check(&self, sampler: &Sampler, pos: Vec3) -> bool {
        if self.check_terrain_bounds && out_of_bounds(sampler.terrain, pos) {
            return false;
        }
        factor(&self.filter, sampler, pos, self.check_placement_map, self.check_topology_radius) > 0.0
    }
}

impl TerrainCheck {
    /// `TerrainCheck.Check`. `num`/`num2` are float locals in the C# and narrow; the comparison pair
    /// is flip-sensitive, so a monument sitting exactly `Extents` off the terrain is on the boundary.
    fn check(&self, sampler: &Sampler, pos: Vec3) -> bool {
        let height = sampler.get_height(pos);
        let below = pos.y - self.extents;
        let above = pos.y + self.extents;
        !(below > height) && !(above < height)
    }
}

/// The global filter's reject test, `globalFilter.GetFactor(vector2) == 0f`. `==` is the game's own
/// comparison here, not a scoring one — do not convert it to [`crate::oracle::bits::Same`], which would stop
/// treating a returned `-0.0` as a reject and flip the gate.
fn global_rejects(filter: Option<&SpawnFilter>, sampler: &Sampler, at: Vec3) -> bool {
    filter.is_some_and(|g| factor(g, sampler, at, true, 0.0) == 0.0)
}

/// `SpawnFilter.GetFactor(Vector3, ...)` — the world-space overload. `normX`/`normZ` are float
/// locals and narrow before the masks are read.
fn factor(
    filter: &SpawnFilter,
    sampler: &Sampler,
    pos: Vec3,
    check_placement_map: bool,
    topology_radius: f32,
) -> f32 {
    let norm_x = sampler.normalize_x(pos.x);
    let norm_z = sampler.normalize_z(pos.z);
    filter.factor(sampler, norm_x, norm_z, check_placement_map, topology_radius)
}

/// `TerrainFilterEx.ApplyTerrainFilters`. Runs *before* the anchors rewrite `pos.y`, which is why
/// it takes the pre-anchor position.
pub(crate) fn apply_terrain_filters(
    filters: &[TerrainFilter],
    sampler: &Sampler,
    pos: Vec3,
    rot: Quat,
    scale: Vec3,
    global: Option<&SpawnFilter>,
) -> bool {
    filters.iter().all(|f| {
        let at = pos + rot.rotate(quat::scale(f.world_position, scale));
        if global_rejects(global, sampler, at) {
            return false;
        }
        f.check(sampler, at)
    })
}

/// `TerrainCheckEx.ApplyTerrainChecks`.
pub(crate) fn apply_terrain_checks(
    checks: &[TerrainCheck],
    sampler: &Sampler,
    pos: Vec3,
    rot: Quat,
    scale: Vec3,
    global: Option<&SpawnFilter>,
) -> bool {
    checks.iter().all(|c| {
        let offset = quat::scale(c.world_position, scale);
        let at = pos + if c.rotate { rot.rotate(offset) } else { offset };
        if global_rejects(global, sampler, at) {
            return false;
        }
        c.check(sampler, at)
    })
}
