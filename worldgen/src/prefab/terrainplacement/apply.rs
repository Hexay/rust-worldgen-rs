//! `TerrainPlacement.Apply`, and the frame and samplers both subclasses' overrides share.
//!
//! The overrides live in [`super::monument`] and [`super::mountain`]; the differences are real, not
//! cosmetic — see there. Everything here is plain managed code (Mono), so a float expression
//! evaluates wide and rounds only at a store to a `float` local or at a `float` parameter.

use super::maps::Maps;
use super::{monument, mountain};
use crate::runtime::par::Par;
use super::{Kind, TerrainPlacement};
use crate::unity::matrix::Matrix4x4;
use crate::unity::quat::{self, Quat};
use crate::terrain::sample::{coordinate, denormalize_x, denormalize_z, for_each_quad};
use crate::terrain::Terrain;
use super::bake::Textures;
use crate::formats::bake::placements::Map;
use crate::unity::{self, v3, Vec3};

/// The per-instance transform and the resolved radius, shared by every override.
pub(crate) struct Frame<'a> {
    pub(crate) placement: &'a TerrainPlacement,
    pub(crate) local_to_world: Matrix4x4,
    pub(crate) world_to_local: Matrix4x4,
    /// `localToWorld.MultiplyPoint3x4(Vector3.zero)`, i.e. the placement's world origin.
    pub(crate) origin: Vec3,
    pub(crate) radius: f32,
}

impl<'a> Frame<'a> {
    /// `TerrainPlacementEx.ApplyTerrainPlacements`' per-placement transform.
    ///
    /// ```csharp
    /// Vector3 pos2 = pos + rot * Vector3.Scale(worldPosition, scale);
    /// Quaternion q = rot * worldRotation;
    /// Matrix4x4 localToWorld = Matrix4x4.TRS(pos2, q, scale);
    /// ```
    pub(crate) fn new(placement: &'a TerrainPlacement, pos: Vec3, rot: Quat, scale: Vec3, exact_inverse: bool) -> Self {
        let world = placement.world_rotation;
        let q = rot.mul(quat::quat(world[0], world[1], world[2], world[3]));
        let pos2 = pos + rot.rotate(quat::scale(placement.world_position, scale));
        let local_to_world = Matrix4x4::trs(pos2, q, scale);
        // `exact_inverse` (`MAPX_WTL_EXACT`) swaps the transcribed native inverse for the f64
        // reference, a diagnostic only; see `Matrix4x4::inverse_wide`.
        let world_to_local =
            if exact_inverse { local_to_world.inverse_wide() } else { local_to_world.inverse() };
        Frame {
            placement,
            world_to_local,
            origin: local_to_world.multiply_point_3x4(v3(0.0, 0.0, 0.0)),
            local_to_world,
            radius: placement.resolved_radius(),
        }
    }

    /// The half-extents the splat, biome and topology overrides rasterise with: `Radius` for
    /// `Monument`, `extents` for `Mountain`. `Monument.ApplyHeight` alone swaps to `extents` when
    /// a blend map is present.
    pub(crate) fn half_extents(&self) -> (f32, f32) {
        match self.placement.kind {
            Kind::Monument => (self.radius, self.radius),
            Kind::Mountain => (self.placement.extents.x, self.placement.extents.z),
        }
    }

    /// The four corners each `ForEachParallel` rasterises, in the C#'s order:
    /// `(-hx,-hz) (hx,-hz) (-hx,hz) (hx,hz)`. The order is load-bearing — the rasteriser is
    /// winding-sensitive and a swapped pair covers nothing at all.
    pub(crate) fn corners(&self, hx: f32, hz: f32) -> [Vec3; 4] {
        let offset = self.placement.offset;
        let at = |dx: f32, dz: f32| self.local_to_world.multiply_point_3x4(offset + v3(dx, 0.0, dz));
        [at(-hx, -hz), at(hx, -hz), at(-hx, hz), at(hx, hz)]
    }

    /// `worldToLocal.MultiplyPoint3x4(new Vector3(DenormalizeX(normX), 0f, DenormalizeZ(normZ)))
    /// - offset` for cell `(x, z)` of a map at `res`.
    pub(crate) fn local(&self, terrain: &Terrain, res: i32, x: i32, z: i32) -> Vec3 {
        // Wide, and measured so: narrowing the product first scores worse. Same for the `uv`
        // division below, and for `MultiplyPoint3x4`.
        let point = v3(
            denormalize_x(terrain, coordinate(x, res)),
            0.0,
            denormalize_z(terrain, coordinate(z, res)),
        );
        self.world_to_local.multiply_point_3x4(point) - self.placement.offset
    }

    /// `((v.x + extents.x) / size.x, (v.z + extents.z) / size.z)` — both narrow at the sampler's
    /// `float` parameters.
    pub(crate) fn uv(&self, v: Vec3) -> (f32, f32) {
        let (extents, size) = (self.placement.extents, self.placement.size);
        let axis = |value: f32, extent: f32, span: f32| {
            ((value as f64 + extent as f64) / span as f64) as f32
        };
        (axis(v.x, extents.x, size.x), axis(v.z, extents.z, size.z))
    }

    /// `Mathf.InverseLerp(Radius, Radius - Fade, v.Magnitude2D())` — the radial weight `Monument`
    /// applies to every map but topology.
    pub(super) fn radial(&self, v: Vec3) -> f32 {
        let radius = self.radius;
        let inner = (radius as f64 - self.placement.fade as f64) as f32;
        unity::inverse_lerp(radius, inner, magnitude_2d(v))
    }
}

/// `Vector3Ex.MagnitudeXZ` — `Mathf.Sqrt(v.x * v.x + v.z * v.z)`.
///
/// **Not** `Vector2.magnitude`, which `TerrainMap.ApplyFilter` uses: `Mathf.Sqrt` takes a `float`,
/// so the sum of squares narrows *before* the square root, where `Vector2.magnitude` spells
/// `(float)Math.Sqrt(x * x + y * y)` and keeps it wide. One rounding apart.
pub(super) fn magnitude_2d(v: Vec3) -> f32 {
    let sum = ((v.x as f64 * v.x as f64) + (v.z as f64 * v.z as f64)) as f32;
    (sum as f64).sqrt() as f32
}

/// `TerrainPlacementEx.ApplyTerrainPlacements` for one placement, then `TerrainPlacement.Apply`.
pub(crate) fn apply(
    placement: &TerrainPlacement,
    bake: &Textures,
    maps: &mut Maps,
    pos: Vec3,
    rot: Quat,
    scale: Vec3,
) -> Result<(), String> {
    apply_with(&Par::new(1), placement, bake, maps, pos, rot, scale)
}

/// [`apply`] with the `Monument` passes' reads fanned out over `par` — see [`monument`].
pub(crate) fn apply_with(
    par: &Par,
    placement: &TerrainPlacement,
    bake: &Textures,
    maps: &mut Maps,
    pos: Vec3,
    rot: Quat,
    scale: Vec3,
) -> Result<(), String> {
    let frame = Frame::new(placement, pos, rot, scale, maps.exact_inverse);
    // Exactly the slots `required_guids` promised to load, resolved through the same `live` set —
    // asking for one it did not name is what the bake's demand-driven build would then fail on.
    let mut loaded: Vec<(&str, &Map)> = Vec::new();
    for (slot, guid) in placement.required_guids() {
        match bake.get(guid) {
            Some(map) => loaded.push((slot, map)),
            None => return Err(format!("{slot} guid {guid} is not in the bake")),
        }
    }
    let at = |slot: &str| loaded.iter().find(|(name, _)| *name == slot).map(|(_, map)| *map);
    let (height, blend) = (at("heightmap"), at("blendmap"));
    let splat_pair = at("splatmap0").zip(at("splatmap1"));
    let live = placement.live();

    match placement.kind {
        Kind::Monument => {
            if live.height {
                monument::height(par, &frame, maps, need(height, "heightmap")?, blend);
            }
            if let Some((splat0, splat1)) = splat_pair {
                monument::splat(par, &frame, maps, splat0, splat1);
            }
            if live.alpha {
                monument::alpha(&frame, maps, need(at("alphamap"), "alphamap")?);
            }
            if live.biome {
                monument::biome(&frame, maps, need(at("biomemap"), "biomemap")?);
            }
            if live.topology {
                monument::topology(par, &frame, maps, need(at("topologymap"), "topologymap")?);
            }
        }
        Kind::Mountain => {
            // Four of six overrides read it: `ApplySplat` and `ApplyBiome` re-sample the height to
            // compute their own weight, so it is needed even where `HeightMap` is false.
            let height = need(height, "heightmap")?;
            if live.height {
                mountain::height(&frame, maps, height);
            }
            if let Some((splat0, splat1)) = splat_pair {
                mountain::splat(&frame, maps, height, splat0, splat1);
            }
            if live.biome {
                mountain::biome(&frame, maps, height, need(at("biomemap"), "biomemap")?);
            }
            if live.topology {
                mountain::topology(&frame, maps, need(at("topologymap"), "topologymap")?);
            }
        }
    }
    // `ApplyWater` is empty on both subclasses, and `ApplyAlpha` is empty on `Mountain`.
    Ok(())
}

fn need<'b>(map: Option<&'b Map>, slot: &str) -> Result<&'b Map, String> {
    map.ok_or_else(|| format!("{slot} is read by this override but was not loaded"))
}

/// The cell bounding box the placement rasterises at `res`, as `(x0, x1, z0, z1)` inclusive.
///
/// Diagnostic, and the one part of the stamp that is observable **without the texture bake**: the
/// corners come from `Matrix4x4::TRS` and `MultiplyPoint3x4` alone, and every cell a capture shows
/// changed at this order has to lie inside it. That makes it a one-sided test of the two native
/// transcriptions in [`crate::unity::matrix`] — it can catch a wrong `TRS`, though it cannot vindicate
/// `inverse`, which only moves the texture lookup.
pub(crate) fn footprint(frame: &Frame, terrain: &Terrain, res: i32) -> Option<(i32, i32, i32, i32)> {
    let (hx, hz) = frame.half_extents();
    let cells = collect(terrain, res, frame.corners(hx, hz));
    let (first, _) = (cells.first()?, cells.len());
    let mut box_ = (first.0, first.0, first.1, first.1);
    for (x, z) in &cells {
        box_ = (box_.0.min(*x), box_.1.max(*x), box_.2.min(*z), box_.3.max(*z));
    }
    Some(box_)
}

/// The rasterised cells, materialised so the body can borrow `maps` mutably.
///
/// `ForEachParallel` splits the same bounding box across threads and visits exactly what
/// `ForEach` does; every body here writes only its own cell, so the order is not observable.
pub(crate) fn collect(terrain: &Terrain, res: i32, corners: [Vec3; 4]) -> Vec<(i32, i32)> {
    let mut cells = Vec::new();
    let [v0, v1, v2, v3] = corners;
    for_each_quad(terrain, res, v0, v1, v2, v3, |x, z| cells.push((x, z)));
    cells
}

/// The eight `if (!shouldN) channel = 0f;` lines both subclasses share.
pub(crate) fn masked_splat(
    placement: &TerrainPlacement,
    splat0: &Map,
    splat1: &Map,
    uv: (f32, f32),
) -> ([f32; 4], [f32; 4]) {
    let mut a = splat0.get_interpolated_vector(uv.0, uv.1);
    let mut b = splat1.get_interpolated_vector(uv.0, uv.1);
    for channel in 0..4 {
        if !placement.should_splat(1 << channel) {
            a[channel] = 0.0;
        }
        if !placement.should_splat(1 << (channel + 4)) {
            b[channel] = 0.0;
        }
    }
    (a, b)
}

/// The five biome weights. The fifth is `1 - x - y - z - w` — a `float` local, so it narrows once —
/// and is masked by bit 16 like the other four.
pub(crate) fn masked_biome(
    placement: &TerrainPlacement,
    biome: &Map,
    uv: (f32, f32),
) -> [f32; 5] {
    let sampled = biome.get_interpolated_vector(uv.0, uv.1);
    let fifth = (1.0
        - sampled[0] as f64
        - sampled[1] as f64
        - sampled[2] as f64
        - sampled[3] as f64) as f32;
    let mut out = [sampled[0], sampled[1], sampled[2], sampled[3], fifth];
    for (channel, slot) in out.iter_mut().enumerate() {
        if !placement.should_biome(1 << channel) {
            *slot = 0.0;
        }
    }
    out
}
