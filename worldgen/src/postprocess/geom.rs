//! Layer access and the 2D footprint geometry the ops share. Post-ops carry no bit-exact contract,
//! so this is plain f64 arithmetic rather than a transcription.

use crate::formats::mapfile::{PrefabData, WorldData};
use crate::unity::quat::Quat;
use crate::unity::v3;

use super::catalog::{Bounds, Catalog};

/// `TerrainMeta.Position.y` and `Size.y` for every generated world.
pub const HEIGHT_ORIGIN: f64 = -500.0;
pub const HEIGHT_SPAN: f64 = 1000.0;
/// `BitUtility.Float2Short` scale — see viewer/docs/format.md "Height scale".
pub const SHORT_MAX: f64 = 32766.0;
/// One height step in metres.
pub const QUANTUM: f64 = HEIGHT_SPAN / SHORT_MAX;

pub const TOPOLOGY_WATER: i32 = 128 | 16384 | 65536; // OCEAN | RIVER | LAKE

pub fn layer<'a>(world: &'a WorldData, name: &str) -> Option<&'a [u8]> {
    world.maps.iter().find(|m| m.name == name).map(|m| m.data.as_slice())
}

pub fn layer_mut<'a>(world: &'a mut WorldData, name: &str) -> Option<&'a mut Vec<u8>> {
    world.maps.iter_mut().find(|m| m.name == name).map(|m| &mut m.data)
}

pub fn shorts(bytes: &[u8]) -> Vec<i16> {
    bytes.as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b)).collect()
}

pub fn ints(bytes: &[u8]) -> Vec<i32> {
    bytes.as_chunks::<4>().0.iter().map(|b| i32::from_le_bytes(*b)).collect()
}

pub fn metres(raw: i16) -> f64 {
    HEIGHT_ORIGIN + raw as f64 / SHORT_MAX * HEIGHT_SPAN
}

pub fn raw(metres: f64) -> i16 {
    ((metres - HEIGHT_ORIGIN) / HEIGHT_SPAN * SHORT_MAX).round().clamp(0.0, i16::MAX as f64) as i16
}

/// Side length of a square layer of `planes` planes of `element`-byte cells, if the length is one.
pub fn side(len: usize, planes: usize, element: usize) -> Option<usize> {
    let cells = len / (planes * element);
    let side = (cells as f64).sqrt().round() as usize;
    (side * side * planes * element == len && side > 0).then_some(side)
}

/// World XZ of a cell centre on a `res`-sample grid spanning the world: sample 0 is the -size/2
/// edge and sample `res - 1` the +size/2 edge (heightmap convention).
pub fn sample_xz(row: usize, col: usize, res: usize, size: u32) -> (f64, f64) {
    let step = size as f64 / (res - 1) as f64;
    (col as f64 * step - size as f64 / 2.0, row as f64 * step - size as f64 / 2.0)
}

/// The texel of a `res`-texel side layer (splat/topology) covering world XZ.
pub fn texel(x: f64, z: f64, res: usize, size: u32) -> (usize, usize) {
    let f = |v: f64| (((v + size as f64 / 2.0) / size as f64 * res as f64).floor() as isize).clamp(0, res as isize - 1) as usize;
    (f(z), f(x))
}

/// A placed prefab's `MonumentInfo.Bounds`, flattened to the XZ plane.
#[derive(Clone, Copy, Debug)]
pub struct Footprint {
    pub center: (f64, f64),
    /// Unit X axis of the prefab in world XZ.
    pub axis_x: (f64, f64),
    pub half: (f64, f64),
}

impl Footprint {
    pub fn of(prefab: &PrefabData, bounds: Bounds) -> Footprint {
        let rotation = Quat::euler(prefab.rotation.x, prefab.rotation.y, prefab.rotation.z);
        let s = prefab.scale;
        let c = bounds.center;
        let offset = rotation.rotate(v3(c[0] * s.x, c[1] * s.y, c[2] * s.z));
        let axis = rotation.rotate(v3(1.0, 0.0, 0.0));
        let norm = ((axis.x as f64).powi(2) + (axis.z as f64).powi(2)).sqrt().max(1e-9);
        Footprint {
            center: ((prefab.position.x + offset.x) as f64, (prefab.position.z + offset.z) as f64),
            axis_x: (axis.x as f64 / norm, axis.z as f64 / norm),
            half: ((bounds.size[0] * s.x).abs() as f64 / 2.0, (bounds.size[2] * s.z).abs() as f64 / 2.0),
        }
    }

    /// Distance in XZ from the footprint rectangle; 0 inside it.
    pub fn distance(&self, x: f64, z: f64) -> f64 {
        let (dx, dz) = (x - self.center.0, z - self.center.1);
        let (ax, az) = self.axis_x;
        let u = dx * ax + dz * az;
        let v = -dx * az + dz * ax;
        let ou = (u.abs() - self.half.0).max(0.0);
        let ov = (v.abs() - self.half.1).max(0.0);
        (ou * ou + ov * ov).sqrt()
    }

    /// Radius of a circle around `center` that contains every point within `d` of the footprint.
    pub fn reach(&self, d: f64) -> f64 {
        (self.half.0 * self.half.0 + self.half.1 * self.half.1).sqrt() + d
    }
}

/// Every prefab in `world` that is a catalog monument matching `target`, with its footprint.
pub fn anchors(world: &WorldData, catalog: &Catalog, target: &str) -> Vec<(usize, Footprint)> {
    world.prefabs.iter().enumerate()
        .filter(|(_, p)| catalog.is_monument(p.id, target))
        .map(|(i, p)| (i, Footprint::of(p, catalog.get(p.id).and_then(|e| e.footprint).unwrap_or_default())))
        .collect()
}

/// Every catalog monument in `world` with a non-empty footprint.
pub fn all_footprints(world: &WorldData, catalog: &Catalog) -> Vec<(usize, Footprint)> {
    world.prefabs.iter().enumerate()
        .filter_map(|(i, p)| {
            let bounds = catalog.get(p.id)?.footprint?;
            (bounds.size[0] > 0.0 && bounds.size[2] > 0.0).then(|| (i, Footprint::of(p, bounds)))
        })
        .collect()
}
