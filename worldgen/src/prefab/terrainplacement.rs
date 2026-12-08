//! `TerrainPlacement` — the half of a monument's authored rules that stamps baked textures into the
//! terrain.
//!
//! `World.SpawnPrefab` runs `ApplyTerrainPlacements` *before* `ApplyTerrainModifiers`
//! ([`crate::prefab::terrainmodifier`]), so a prefab carrying both stamps first and adds its discs after.
//!
//! ```csharp
//! Vector3 pos2 = pos + rot * Vector3.Scale(placement.worldPosition, scale);
//! Quaternion q = rot * placement.worldRotation;
//! Matrix4x4 localToWorld = Matrix4x4.TRS(pos2, q, scale);
//! placement.Apply(localToWorld, localToWorld.inverse);
//! ```
//!
//! Two concrete subclasses reach the monument tier: [`Kind::Monument`] (81 of the 85 placements in
//! the corpus) and [`Kind::Mountain`] (`mountain_1` … `mountain_5`). They differ in more than
//! constants — see [`apply`] — so they are separate transcriptions rather than one with flags.
//!
//! The pixels behind the eight `Texture2DRef`s are asset data, reached through
//! [`crate::texturedata::Bake`]. `Matrix4x4::TRS` and `Matrix4x4::inverse` are native C++; see
//! [`crate::unity::matrix`].

pub(crate) mod apply;
pub(crate) mod bake;
pub(crate) mod blend;
pub(crate) mod maps;
pub(crate) mod monument;
pub(crate) mod mountain;

use crate::terrain::flags;
use crate::formats::json::Value;
use crate::unity::{v3, Vec3};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Monument,
    Mountain,
}

/// The `Texture2DRef` slots, by the field name the dump writes; `watermap` is never read — see `live`.
#[derive(Clone, Debug, Default)]
pub(crate) struct Guids {
    pub(crate) heightmap: String,
    pub(crate) splatmap0: String,
    pub(crate) splatmap1: String,
    pub(crate) alphamap: String,
    pub(crate) biomemap: String,
    pub(crate) topologymap: String,
    pub(crate) blendmap: String,
}

#[derive(Clone, Debug)]
pub(crate) struct TerrainPlacement {
    pub(crate) kind: Kind,
    /// `Monument.Radius`, unused by `Mountain`. Zero means "use `extents.x`", which the C# resolves
    /// by *writing the field back* — so the first `Apply*` to run fixes it for the rest.
    pub(crate) radius: f32,
    pub(crate) fade: f32,
    pub(crate) auto_cliff_splat: bool,
    pub(crate) auto_cliff_topology: bool,
    pub(crate) remove_existing_topology: bool,
    pub(crate) size: Vec3,
    pub(crate) extents: Vec3,
    pub(crate) offset: Vec3,
    pub(crate) height_map: bool,
    pub(crate) alpha_map: bool,
    pub(crate) splat_mask: i32,
    pub(crate) biome_mask: i32,
    pub(crate) topology_mask: i32,
    pub(crate) guids: Guids,
    pub(crate) world_position: Vec3,
    pub(crate) world_rotation: [f32; 4],
}

impl TerrainPlacement {
    /// `Monument`'s `if (Radius == 0f) Radius = extents.x;`, which every override opens with.
    /// It assigns to the serialised field, so it is idempotent and shared — modelled here by
    /// resolving once up front rather than by mutating.
    pub(crate) fn resolved_radius(&self) -> f32 {
        if self.radius == 0.0 {
            self.extents.x
        } else {
            self.radius
        }
    }

    /// `ShouldSplat(id)` and friends default `id` to `-1`, so the no-argument form is just
    /// "the mask is non-zero". A slot whose texture does not resolve is always false.
    pub(crate) fn should_splat(&self, id: i32) -> bool {
        self.splat_mask & id != 0
    }

    pub(crate) fn should_biome(&self, id: i32) -> bool {
        self.biome_mask & id != 0
    }

    pub(crate) fn should_topology(&self, id: i32) -> bool {
        self.topology_mask & id != 0
    }

    /// Which of the six `Apply*` overrides actually run: the `Should*` set, with "the texture
    /// reference is non-empty" standing in for `isValid`, **and** the subclass's override having a
    /// body.
    ///
    /// That last clause is not pedantry. `TerrainPlacement.Apply` dispatches on `Should*` alone, so
    /// `mountain_1` passes `ShouldAlpha()` — `AlphaMap` is true and its `alphamap` guid resolves —
    /// and then lands in `Mountain.ApplyAlpha`, which is empty. `ApplyWater` is empty on *both*
    /// subclasses, so no `watermap` is read by anything. The bake is demand-driven and drops both,
    /// so counting them here would ask it for textures it deliberately does not carry.
    pub(crate) fn live(&self) -> Live {
        let g = &self.guids;
        let on = |guid: &str, flag: bool| flag && !guid.is_empty();
        Live {
            height: on(&g.heightmap, self.height_map),
            splat: on(&g.splatmap0, self.splat_mask != 0) && !g.splatmap1.is_empty(),
            alpha: self.kind == Kind::Monument && on(&g.alphamap, self.alpha_map),
            biome: on(&g.biomemap, self.biome_mask != 0),
            topology: on(&g.topologymap, self.topology_mask != 0),
        }
    }

    /// The terrain maps this placement writes.
    ///
    /// Empty means the placement is inert and can be skipped without losing anything;
    /// `underwater_lab_{a,b,c,d}` are the corpus's only such case. Anything else needs the bake,
    /// and a caller without one should say so rather than write a partial map.
    pub(crate) fn writes(&self) -> Vec<&'static str> {
        let live = self.live();
        [
            ("heightmap", live.height),
            ("alphamap", live.alpha),
            ("splatmap", live.splat),
            ("biomemap", live.biome),
            ("topologymap", live.topology),
        ]
        .into_iter()
        .filter(|(_, on)| *on)
        .map(|(name, _)| name)
        .collect()
    }

    /// `(slot, guid)` for every texture [`apply::apply`](crate::prefab::terrainplacement::apply::apply)
    /// will read — the load list, which is **not** the same as [`Self::writes`].
    ///
    /// Two maps are read without being written to a layer of their own: a `Monument`'s `blendmap`
    /// supplies `ApplyHeight`'s weight in place of the radial falloff, and a `Mountain` re-samples
    /// its `heightmap` inside `ApplySplat` and `ApplyBiome` to compute theirs. Leaving either out
    /// makes the loaded set disagree with what the overrides ask for, which surfaces as a
    /// mid-stage "not in the bake" rather than as a missing map.
    pub(crate) fn required_guids(&self) -> Vec<(&'static str, &str)> {
        let g = &self.guids;
        let live = self.live();
        let mountain_reads_height =
            self.kind == Kind::Mountain && (live.splat || live.biome) && !g.heightmap.is_empty();
        let blend = self.kind == Kind::Monument && live.height && !g.blendmap.is_empty();
        [
            ("heightmap", (live.height || mountain_reads_height).then_some(g.heightmap.as_str())),
            ("splatmap0", live.splat.then_some(g.splatmap0.as_str())),
            ("splatmap1", live.splat.then_some(g.splatmap1.as_str())),
            ("alphamap", live.alpha.then_some(g.alphamap.as_str())),
            ("biomemap", live.biome.then_some(g.biomemap.as_str())),
            ("topologymap", live.topology.then_some(g.topologymap.as_str())),
            ("blendmap", blend.then_some(g.blendmap.as_str())),
        ]
        .into_iter()
        .filter_map(|(slot, guid)| guid.map(|guid| (slot, guid)))
        .collect()
    }
}

/// Which `Apply*` overrides a placement will run. See [`TerrainPlacement::live`].
#[derive(Clone, Copy, Debug)]
pub(crate) struct Live {
    pub(crate) height: bool,
    pub(crate) splat: bool,
    pub(crate) alpha: bool,
    pub(crate) biome: bool,
    pub(crate) topology: bool,
}

/// Reads a `terrainPlacements` array of `monuments.json`.
pub(crate) fn read(entries: &[Value]) -> Result<Vec<TerrainPlacement>, String> {
    entries.iter().map(one).collect()
}

fn one(entry: &Value) -> Result<TerrainPlacement, String> {
    let float = |key: &str, fallback: f32| entry.get(key).and_then(Value::f32).unwrap_or(fallback);
    let flag = |key: &str| matches!(entry.get(key), Some(Value::Bool(true)));
    let vector = |key: &str| {
        entry.get(key).and_then(Value::vec3).map(|c| v3(c[0], c[1], c[2])).unwrap_or_default()
    };
    let guid = |key: &str| {
        entry
            .path(&format!("{key}.guid"))
            .and_then(Value::string)
            .unwrap_or_default()
            .to_string()
    };
    let mask = |key: &str, table: &[(&str, i32)]| -> Result<i32, String> {
        match entry.get(key).and_then(Value::string) {
            Some(text) => flags::parse(text, table),
            None => Ok(entry.get(key).and_then(Value::i64).unwrap_or(0) as i32),
        }
    };

    let kind = match entry.get("$type").and_then(Value::string).unwrap_or_default() {
        "Monument" => Kind::Monument,
        "Mountain" => Kind::Mountain,
        other => return Err(format!("unported TerrainPlacement subclass {other:?}")),
    };
    let rotation = entry.get("worldRotation").map(Value::array).unwrap_or_default();
    let at = |index: usize| rotation.get(index).and_then(Value::f32).unwrap_or_default();

    Ok(TerrainPlacement {
        kind,
        radius: float("Radius", 0.0),
        // The two subclasses disagree on the default, and the dump always writes the field.
        fade: float("Fade", 10.0),
        auto_cliff_splat: flag("AutoCliffSplat"),
        auto_cliff_topology: flag("AutoCliffTopology"),
        remove_existing_topology: flag("RemoveExistingTopology"),
        size: vector("size"),
        extents: vector("extents"),
        offset: vector("offset"),
        height_map: flag("HeightMap"),
        alpha_map: flag("AlphaMap"),
        splat_mask: mask("SplatMask", &flags::SPLATS)?,
        biome_mask: mask("BiomeMask", &flags::BIOMES)?,
        topology_mask: mask("TopologyMask", &flags::TOPOLOGIES)?,
        guids: Guids {
            heightmap: guid("heightmap"),
            splatmap0: guid("splatmap0"),
            splatmap1: guid("splatmap1"),
            alphamap: guid("alphamap"),
            biomemap: guid("biomemap"),
            topologymap: guid("topologymap"),
            blendmap: guid("blendmap"),
        },
        world_position: vector("worldPosition"),
        world_rotation: [at(0), at(1), at(2), at(3)],
    })
}

#[cfg(test)]
mod tests;
