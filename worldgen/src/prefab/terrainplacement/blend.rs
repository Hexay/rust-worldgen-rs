//! `Monument.HeightBlendOverlapsTopology` (27148878+): a monument whose height blend would touch a
//! masked topology texel (River, by default) is rejected before `ApplyTerrainChecks`.
//!
//! `CreateBlendCells` covers the blend area in 8 m cells, keeps those with any blend, and groups
//! them in 4x4 tiles; the test is then outer disc → tile disc → cell disc, each a
//! `TerrainTopologyMap.HasTopology` (flat scan here; the game's hierarchy query is asserted equal by
//! its own `topology_hierarchy_validate`). Mono throughout except `HasTopology`, so expressions
//! evaluate wide and narrow at each `float` store or parameter.

use super::apply::magnitude_2d;
use super::{Kind, TerrainPlacement};
use crate::formats::bake::placements::Map;
use crate::terrain::sample::{self, normalize_x, normalize_z};
use crate::terrain::Terrain;
use crate::unity::matrix::Matrix4x4;
use crate::unity::quat::{self, Quat};
use crate::unity::{self, v2, v3, Vec2, Vec3};

const CELLS_PER_TILE: i32 = 4;
const CELL_REACH: f32 = 5.656854;

#[derive(Clone, Debug)]
struct Tile {
    center: Vec2,
    radius: f32,
    cells: std::ops::Range<usize>,
}

/// One `Monument` placement's cached blend cells — what `CreateBlendCells` leaves on the attribute.
#[derive(Clone, Debug)]
pub(crate) struct BlendCells {
    placement: TerrainPlacement,
    cells: Vec<Vec2>,
    tiles: Vec<Tile>,
    outer_radius: f32,
}

impl BlendCells {
    /// `None` when the override returns false before reading any cell: not a `Monument`, or
    /// `!ShouldHeight()`. `blend` is the placement's `blendmap`, `None` when `!isValid`.
    pub(crate) fn new(placement: &TerrainPlacement, blend: Option<&Map>) -> Option<BlendCells> {
        if placement.kind != Kind::Monument || !placement.live().height {
            return None;
        }
        let radius = placement.resolved_radius();
        let (hx, hz) = match blend {
            Some(_) => (placement.extents.x, placement.extents.z),
            None => (radius, radius),
        };
        let count_x = unity::ceil_to_int((2.0 * hx as f64 / 8.0) as f32);
        let count_z = unity::ceil_to_int((2.0 * hz as f64 / 8.0) as f32);
        let mut cells: Vec<Vec2> = Vec::new();
        let mut tiles = Vec::new();
        let mut outer = 0.0f32;
        for i in (0..count_z).step_by(CELLS_PER_TILE as usize) {
            for j in (0..count_x).step_by(CELLS_PER_TILE as usize) {
                let start = cells.len();
                for k in i..(i + CELLS_PER_TILE).min(count_z) {
                    for l in j..(j + CELLS_PER_TILE).min(count_x) {
                        let center = v3(
                            ((l as f64 + 0.5) * 8.0 - hx as f64) as f32,
                            0.0,
                            ((k as f64 + 0.5) * 8.0 - hz as f64) as f32,
                        );
                        if cell_has_blend(placement, radius, blend, center) {
                            let item = v2(placement.offset.x + center.x, placement.offset.z + center.z);
                            cells.push(item);
                            outer = outer.max(item.magnitude());
                        }
                    }
                }
                if cells.len() == start {
                    continue;
                }
                let mut sum = v2(0.0, 0.0);
                for c in &cells[start..] {
                    sum = v2(sum.x + c.x, sum.y + c.y);
                }
                let n = (cells.len() - start) as f32;
                let center = v2(sum.x / n, sum.y / n);
                let mut reach = 0.0f32;
                for c in &cells[start..] {
                    reach = reach.max(v2(c.x - center.x, c.y - center.y).magnitude());
                }
                tiles.push(Tile { center, radius: reach, cells: start..cells.len() });
            }
        }
        Some(BlendCells { placement: placement.clone(), cells, tiles, outer_radius: outer })
    }

    /// `TerrainPlacementEx.HeightBlendOverlapsTopology`'s per-placement call, with its
    /// `GetLocalToWorld`.
    pub(crate) fn overlaps(
        &self,
        terrain: &Terrain,
        topology: &[i32],
        pos: Vec3,
        rot: Quat,
        scale: Vec3,
        mask: i32,
    ) -> bool {
        let p = &self.placement;
        let world = p.world_rotation;
        let q = rot.mul(quat::quat(world[0], world[1], world[2], world[3]));
        let local_to_world = Matrix4x4::trs(pos + rot.rotate(quat::scale(p.world_position, scale)), q, scale);
        // `Matrix4x4.lossyScale` is a native icall; this is the transform form, which only moves a
        // unit scale by an ulp — immaterial against a disc compared in whole cells.
        let lossy = unity::lossyscale::lossy_scale(std::iter::once((q, scale)));
        let s = lossy.x.abs().max(lossy.z.abs()) as f64;
        let reach = (CELL_REACH as f64 * s + terrain.extent.x as f64 / terrain.splat_res as f64) as f32;
        let has = |local: Vec3, radius: f32| {
            let at = local_to_world.multiply_point_3x4(local);
            sample::has_topology(terrain, topology, normalize_x(terrain, at.x), normalize_z(terrain, at.z), radius, mask)
        };
        let scaled = |r: f32| (r as f64 * s + reach as f64) as f32;
        if !has(v3(0.0, 0.0, 0.0), scaled(self.outer_radius)) {
            return false;
        }
        for tile in &self.tiles {
            if !has(v3(tile.center.x, 0.0, tile.center.y), scaled(tile.radius)) {
                continue;
            }
            if self.cells[tile.cells.clone()].iter().any(|c| has(v3(c.x, 0.0, c.y), reach)) {
                return true;
            }
        }
        false
    }
}

/// `Monument.CellHasBlend`: any raw alpha byte in the cell's clamped texel window, or, without a
/// blend map, a non-zero radial weight at the cell's point nearest the origin.
fn cell_has_blend(p: &TerrainPlacement, radius: f32, blend: Option<&Map>, c: Vec3) -> bool {
    let Some(map) = blend else {
        // `Mathf.Clamp(0f, min, max)` — the value is 0, so this is the nearest point to the origin.
        let near = |v: f32| unity::clamp(0.0, v - 4.0, v + 4.0);
        let local = v3(near(c.x), 0.0, near(c.z));
        let inner = (radius as f64 - p.fade as f64) as f32;
        return unity::inverse_lerp(radius, inner, magnitude_2d(local)) > 0.0;
    };
    let texel = |v: f32, edge: f32, extent: f32, size: f32, texels: i32, ceil: bool| {
        let t = ((v as f64 + edge as f64 + extent as f64) / size as f64 * (texels - 1) as f64) as f32;
        let t = if ceil { (t as f64).ceil() } else { (t as f64).floor() } as i32;
        unity::clamp_int(t, 1, texels - 2)
    };
    let x0 = texel(c.x, -4.0, p.extents.x, p.size.x, map.width, false);
    let x1 = texel(c.x, 4.0, p.extents.x, p.size.x, map.width, true);
    let z0 = texel(c.z, -4.0, p.extents.z, p.size.z, map.height, false);
    let z1 = texel(c.z, 4.0, p.extents.z, p.size.z, map.height, true);
    (z0..=z1).any(|z| (x0..=x1).any(|x| map.colour(x, z)[3] > 0))
}
